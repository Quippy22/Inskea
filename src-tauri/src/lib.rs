use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use tauri::{Emitter, Manager};

mod catalogue;
mod fs_ops;
mod library;
mod setup;
mod updater;

/// Give the process the same AppUserModelID the NSIS shortcut uses, so the
/// taskbar, jump lists, and notifications group under the installed app.
#[cfg(windows)]
fn set_app_user_model_id(identifier: &str) {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

    let app_id: Vec<u16> = identifier
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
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

#[tauri::command]
fn set_window_title(window: tauri::Window, title: String) {
    let _ = window.set_title(&title);
}

#[tauri::command]
fn close_window(window: tauri::Window, state: tauri::State<CloseGuard>) {
    state.confirmed.store(true, Ordering::SeqCst);
    let _ = window.close();
}

#[tauri::command]
fn arm_close_guard(state: tauri::State<CloseGuard>) {
    state.armed.store(true, Ordering::SeqCst);
}

/// Check whether a command-line argument names an Inskea drawing.
fn is_skea_arg(arg: &str) -> bool {
    if arg.starts_with('-') {
        return false;
    }
    fs_ops::decode_file_uri(arg)
        .to_ascii_lowercase()
        .ends_with(".skea")
}

/// Turn an OS argument into an absolute path.
fn resolve_arg(arg: &str, cwd: Option<&Path>) -> Option<String> {
    let decoded = fs_ops::decode_file_uri(arg);
    let path = Path::new(&decoded);
    if path.is_absolute() || fs_ops::is_windows_drive_path(&decoded) {
        return Some(decoded);
    }
    cwd?.join(path).to_str().map(str::to_string)
}

fn find_skea_arg<'a>(args: impl Iterator<Item = &'a str>, cwd: Option<&Path>) -> Option<String> {
    args.skip(1)
        .find(|arg| is_skea_arg(arg))
        .and_then(|arg| resolve_arg(arg, cwd))
}

#[tauri::command]
fn startup_file() -> Option<String> {
    let cwd = std::env::current_dir().ok();
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    find_skea_arg(args.iter().map(String::as_str), cwd.as_deref())
}

static FONT_DATA_CACHE: OnceLock<fs_ops::FileStatCache<String>> = OnceLock::new();

fn load_font_data(
    paths: &[PathBuf],
    cache: &fs_ops::FileStatCache<String>,
) -> Result<Vec<String>, String> {
    use base64::Engine;
    let items: Vec<(PathBuf, fs_ops::FileStat)> = paths
        .iter()
        .map(|p| Ok((p.clone(), fs_ops::file_stat(p)?)))
        .collect::<Result<Vec<_>, String>>()?;
    cache.get_or_compute_batch(&items, |path| {
        let bytes = fs::read(path).map_err(|e| format!("failed to read font: {e}"))?;
        Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
    })
}

#[tauri::command]
async fn get_documents_dir(app_handle: tauri::AppHandle) -> Result<String, String> {
    fs_ops::run_blocking("documents dir", move || {
        setup::documents_dir(&app_handle).map(|p| p.to_string_lossy().to_string())
    })
    .await
}

#[tauri::command]
async fn save_settings(app_handle: tauri::AppHandle, content: String) -> Result<(), String> {
    fs_ops::run_blocking("settings", move || {
        let path = setup::settings_file(&app_handle)?;
        fs_ops::write_atomic(&path, content.as_bytes())
    })
    .await
}

#[tauri::command]
async fn load_settings(app_handle: tauri::AppHandle) -> Result<String, String> {
    fs_ops::run_blocking("settings", move || {
        let path = setup::settings_file(&app_handle)?;
        if path.exists() {
            fs::read_to_string(&path).map_err(|e| format!("failed to read settings: {e}"))
        } else {
            Ok(String::new())
        }
    })
    .await
}

#[tauri::command]
async fn get_font_paths(app_handle: tauri::AppHandle) -> Result<Vec<String>, String> {
    fs_ops::run_blocking("font", move || {
        setup::install_fonts(&app_handle).map(|paths| {
            paths
                .iter()
                .map(|p| p.to_string_lossy().to_string())
                .collect()
        })
    })
    .await
}

/// Return the installed font files as base64, so PNG export can embed them in
/// the intermediate SVG. Results are cached by `(mtime, size)` and encoded in parallel.
#[tauri::command]
async fn get_font_data(app_handle: tauri::AppHandle) -> Result<Vec<String>, String> {
    fs_ops::run_blocking("font", move || {
        let paths = setup::existing_installed_font_paths(&app_handle)?;
        let cache = FONT_DATA_CACHE.get_or_init(|| fs_ops::FileStatCache::new(64));
        load_font_data(&paths, cache)
    })
    .await
}

#[tauri::command]
async fn check_for_update() -> Result<updater::UpdateCheck, String> {
    fs_ops::run_blocking("update", updater::check_for_update).await
}

#[tauri::command]
async fn install_update(
    app_handle: tauri::AppHandle,
    release_url: String,
    asset_name: Option<String>,
    asset_url: Option<String>,
) -> Result<updater::UpdateOutcome, String> {
    fs_ops::run_blocking("update", move || {
        updater::install_or_open(
            &app_handle,
            &release_url,
            asset_name.as_deref(),
            asset_url.as_deref(),
        )
    })
    .await
}

#[tauri::command]
fn relaunch_app(
    app_handle: tauri::AppHandle,
    state: tauri::State<CloseGuard>,
) -> Result<(), String> {
    state.confirmed.store(true, Ordering::SeqCst);
    if let Err(err) = updater::relaunch(&app_handle) {
        state.confirmed.store(false, Ordering::SeqCst);
        return Err(err);
    }
    Ok(())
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
            if let Some(path) =
                find_skea_arg(argv.iter().map(String::as_str), Some(Path::new(&cwd)))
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
            fs_ops::file_exists,
            fs_ops::save_file,
            fs_ops::save_file_binary,
            fs_ops::load_skea,
            fs_ops::read_image_data,
            catalogue::list_catalogue_snippets,
            catalogue::save_catalogue_snippet,
            catalogue::delete_catalogue_snippet,
            catalogue::open_catalogue_dir,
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
            library::list_canvases,
            library::load_canvas_meta,
            library::set_canvas_pinned,
            library::record_canvas_opened,
            library::set_canvas_custom_preview,
            library::open_directory,
            library::delete_canvas,
            library::rename_canvas,
            library::restore_canvas_meta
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
        .build(context)
        .expect("error while building tauri application")
        .run(|_app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                updater::run_pending_on_exit();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{is_skea_arg, resolve_arg};
    use std::path::Path;

    #[test]
    fn command_line_drawing_arguments_are_recognized() {
        assert!(is_skea_arg("drawing.skea"));
        assert!(is_skea_arg("file:///tmp/drawing.skea"));
        assert!(is_skea_arg("file:///tmp/my%20drawing.skea"));
        assert!(is_skea_arg("file:///C:/Users/Alice%20Smith/plan.SKEA"));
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
        assert_eq!(
            resolve_arg("file:///tmp/my%20drawing.skea", None).as_deref(),
            Some("/tmp/my drawing.skea")
        );
        assert_eq!(
            resolve_arg("file:///C:/Users/Alice%20Smith/plan.skea", None).as_deref(),
            Some("C:/Users/Alice Smith/plan.skea")
        );
    }

    #[test]
    fn font_data_cache_encodes_in_order_and_invalidates_on_change() {
        let dir = std::env::temp_dir().join(format!("inskea-font-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f1 = dir.join("regular.ttf");
        let f2 = dir.join("italic.ttf");
        std::fs::write(&f1, b"font-one").unwrap();
        std::fs::write(&f2, b"font-two").unwrap();

        let cache = super::fs_ops::FileStatCache::new(16);
        let first = super::load_font_data(&[f1.clone(), f2.clone()], &cache).unwrap();
        assert_eq!(first, vec!["Zm9udC1vbmU=", "Zm9udC10d28="]);

        // Second read hits cache and preserves order.
        let second = super::load_font_data(&[f1.clone(), f2.clone()], &cache).unwrap();
        assert_eq!(second, first);

        // Changing file size invalidates only the changed file.
        std::fs::write(&f2, b"font-two-updated").unwrap();
        let third = super::load_font_data(&[f1.clone(), f2.clone()], &cache).unwrap();
        assert_eq!(third[0], "Zm9udC1vbmU=");
        assert_ne!(third[1], first[1]);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
