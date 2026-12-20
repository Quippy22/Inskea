//! Runtime setup helpers: enforce the app's on-disk directory layout and
//! install bundled dependencies (fonts) on first launch.

use std::fs;
#[cfg(any(target_os = "linux", test))]
use std::path::Component;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use rayon::prelude::*;
use tauri::{AppHandle, Manager};

#[cfg(target_os = "linux")]
use crate::fs_ops::write_atomic;
use crate::fs_ops::{rename_replace, temp_sibling_path};

/// Serializes font installation between background startup setup and frontend `get_font_paths`.
static FONT_INSTALL_LOCK: Mutex<()> = Mutex::new(());

/// Font files the app needs, with their upstream sources.
const FONTS: &[(&str, &str)] = &[
    (
        "Cabin-Variable.ttf",
        "https://raw.githubusercontent.com/google/fonts/main/ofl/cabin/Cabin%5Bwdth%2Cwght%5D.ttf",
    ),
    (
        "Cabin-Italic-Variable.ttf",
        "https://raw.githubusercontent.com/google/fonts/main/ofl/cabin/Cabin-Italic%5Bwdth%2Cwght%5D.ttf",
    ),
    (
        "OFL.txt",
        "https://raw.githubusercontent.com/google/fonts/main/ofl/cabin/OFL.txt",
    ),
];

/// Build a `ureq::Agent` with a global timeout.
pub fn http_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .build(),
    )
}

/// Resolve the app-data directory, creating it if needed.
pub fn app_data_dir(handle: &AppHandle) -> Result<PathBuf, String> {
    let dir = handle
        .path()
        .app_data_dir()
        .map_err(|e| format!("failed to resolve app data dir: {e}"))?;
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create app data dir: {e}"))?;
    Ok(dir)
}

/// Resolve the default drawing folder (`<Documents>/Inskea`), creating it if
/// needed. Falls back to app-data when the platform documents dir is unavailable.
pub fn documents_dir(handle: &AppHandle) -> Result<PathBuf, String> {
    let dir = match handle.path().document_dir() {
        Ok(documents) => documents.join("Inskea"),
        Err(_) => app_data_dir(handle)?.join("documents"),
    };
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create documents dir: {e}"))?;
    Ok(dir)
}

/// Resolve the settings file path, creating its parent directory if needed.
pub fn settings_file(handle: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(handle)?.join("settings.toml"))
}

/// Resolve the global-snippet directory inside app-data, creating it if needed.
pub fn catalogue_dir(handle: &AppHandle) -> Result<PathBuf, String> {
    let dir = app_data_dir(handle)?.join("catalogue");
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create catalogue dir: {e}"))?;
    Ok(dir)
}

/// Resolve the persisted Main Menu metadata file (`canvas_meta.json`) inside app-data.
pub fn canvas_meta_file(handle: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(handle)?.join("canvas_meta.json"))
}

/// Create a directory (and parents if needed) with owner-only (`0o700`) permissions on Unix.
pub fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("failed to create directory: {e}"))?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("failed to set directory permissions: {e}"))?;
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir).map_err(|e| format!("failed to create directory: {e}"))?;
    }
    Ok(())
}

/// Resolve a user-owned staging directory for downloaded update packages,
/// preferring `app_cache_dir` and falling back to `app_data_dir`.
pub fn update_staging_dir(handle: &AppHandle) -> Result<PathBuf, String> {
    let base = handle
        .path()
        .app_cache_dir()
        .or_else(|_| handle.path().app_data_dir())
        .map_err(|e| format!("failed to resolve update staging dir: {e}"))?;
    let dir = base.join("update-staging");
    ensure_private_dir(&dir)?;
    Ok(dir)
}

/// Resolve the bundled-fonts directory inside app-data, creating it if needed.
pub fn fonts_dir(handle: &AppHandle) -> Result<PathBuf, String> {
    let dir = app_data_dir(handle)?.join("fonts");
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create fonts dir: {e}"))?;
    Ok(dir)
}

fn copy_file_atomic(src: &Path, dest: &Path) -> Result<(), String> {
    let tmp = temp_sibling_path(dest)?;
    if let Err(e) = fs::copy(src, &tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed to install the bundled font: {e}"));
    }
    rename_replace(&tmp, dest)
}

fn download(url: &str, file: &Path) -> Result<(), String> {
    let agent = http_agent(Duration::from_secs(30));
    let mut resp = agent
        .get(url)
        .header("User-Agent", concat!("Inskea/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("request failed: {e}"))?;
    let tmp = temp_sibling_path(file)?;
    let write_result = (|| -> Result<(), String> {
        let mut output =
            fs::File::create(&tmp).map_err(|e| format!("failed to create file: {e}"))?;
        std::io::copy(&mut resp.body_mut().as_reader(), &mut output)
            .map_err(|e| format!("failed to write file: {e}"))?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    rename_replace(&tmp, file)
}

/// Locate a font shipped in the app's resource directory.
fn bundled_font(handle: &AppHandle, name: &str) -> Option<PathBuf> {
    let path = handle.path().resource_dir().ok()?.join("fonts").join(name);
    path.is_file().then_some(path)
}

/// Contiguous prefix of installed `.ttf` font files (regular, then italic).
/// Stops at the first missing file so positions stay meaningful.
pub fn existing_installed_font_paths(handle: &AppHandle) -> Result<Vec<PathBuf>, String> {
    let dir = fonts_dir(handle)?;
    Ok(FONTS
        .iter()
        .filter(|(name, _)| name.ends_with(".ttf"))
        .map(|(name, _)| dir.join(name))
        .take_while(|path| path.is_file() && fs::metadata(path).is_ok_and(|m| m.len() > 0))
        .collect())
}

/// Install the fonts into app-data, preferring the copies bundled with the
/// app (so the first launch works offline) and falling back to a download.
/// Idempotent. Returns the installed font file paths (regular + italic).
pub fn install_fonts(handle: &AppHandle) -> Result<Vec<PathBuf>, String> {
    let _guard = FONT_INSTALL_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = fonts_dir(handle)?;

    // Gather missing assets first, then copy/download them concurrently.
    let pending: Vec<(&str, &str, PathBuf, Option<PathBuf>)> = FONTS
        .iter()
        .filter_map(|&(name, url)| {
            let file = dir.join(name);
            if file.is_file() && fs::metadata(&file).is_ok_and(|m| m.len() > 0) {
                None
            } else {
                Some((name, url, file, bundled_font(handle, name)))
            }
        })
        .collect();

    let outcomes: Vec<(&str, Result<(), String>)> = pending
        .par_iter()
        .map(|(name, url, file, bundled)| {
            let result = match bundled {
                Some(src) => copy_file_atomic(src, file),
                None => download(url, file),
            };
            (*name, result)
        })
        .collect();

    for (name, result) in outcomes {
        if let Err(e) = result {
            // The licence file is informational; a missing font still blocks
            // registration, but the licence must not.
            if name.ends_with(".ttf") {
                return Err(e);
            }
            log::warn!("could not install {name}: {e}");
        }
    }
    existing_installed_font_paths(handle)
}

/// Return `true` if `exe` looks like a stable installed executable rather than a
/// Cargo build output (`target/debug`, `target/release`) or ephemeral mount (AppImage / `/tmp`).
#[cfg(any(target_os = "linux", test))]
fn should_create_desktop_entry(exe: &Path, is_appimage_env: bool) -> bool {
    if is_appimage_env || !exe.is_absolute() {
        return false;
    }
    if exe.starts_with("/tmp") || exe.starts_with("/var/tmp") {
        return false;
    }
    let segments: Vec<&str> = exe
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect();
    if segments.iter().any(|seg| seg.starts_with(".mount_")) {
        return false;
    }
    for (idx, seg) in segments.iter().enumerate() {
        if *seg == "target" {
            let next = segments.get(idx + 1).copied();
            let next_after = segments.get(idx + 2).copied();
            if matches!(next, Some("debug" | "release" | "deps"))
                || matches!(next_after, Some("debug" | "release" | "deps"))
            {
                return false;
            }
        }
    }
    true
}

/// Escape an argument for the FreeDesktop Desktop Entry `Exec=` key.
///
/// Per the Desktop Entry Specification, string-level unescaping runs before
/// Exec argument unquoting, so inside double quotes `\`, `"`, `$`, and `` ` ``
/// must be double-escaped (`\\\\`, `\\"`, `\\$`, `` \\` ``) and `%` escaped as `%%`.
#[cfg(any(target_os = "linux", test))]
fn escape_xdg_exec_arg(arg: &str) -> Option<String> {
    if arg.is_empty()
        || arg
            .chars()
            .any(|ch| matches!(ch, '\0' | '\n' | '\r' | '\t'))
    {
        return None;
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    for ch in arg.chars() {
        match ch {
            '\\' => out.push_str("\\\\\\\\"),
            '"' => out.push_str("\\\\\""),
            '$' => out.push_str("\\\\$"),
            '`' => out.push_str("\\\\`"),
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    Some(out)
}

#[cfg(target_os = "linux")]
fn ensure_desktop_integration() {
    if cfg!(debug_assertions) {
        return;
    }
    let Ok(home) = std::env::var("HOME") else {
        return;
    };
    let apps_dir = PathBuf::from(&home).join(".local/share/applications");
    let desktop_file = apps_dir.join("inskea.desktop");

    if desktop_file.exists() {
        return;
    }

    let Ok(exe) = std::env::current_exe().and_then(fs::canonicalize) else {
        return;
    };
    if !should_create_desktop_entry(&exe, std::env::var_os("APPIMAGE").is_some()) {
        return;
    }
    let Some(exec_cmd) = exe.to_str().and_then(escape_xdg_exec_arg) else {
        return;
    };

    if fs::create_dir_all(&apps_dir).is_err() {
        return;
    }
    let content = format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=Inskea\n\
Comment=An infinite canvas for your ideas\n\
Exec={exec_cmd} %F\n\
Icon=inskea\n\
Terminal=false\n\
Categories=Graphics;Office;\n\
MimeType=application/x-inskea;\n\
StartupWMClass=inskea\n"
    );

    if write_atomic(&desktop_file, content.as_bytes()).is_ok() {
        if let Err(err) = std::process::Command::new("update-desktop-database")
            .arg(&apps_dir)
            .status()
        {
            log::debug!("update-desktop-database unavailable: {err}");
        }
    }
}

/// Create required local directories immediately, then offload potentially slow
/// setup (font downloads and Linux desktop-database refresh) to a background worker
/// so startup is never blocked on slow/offline networks.
pub fn run(handle: &AppHandle) -> Result<(), String> {
    documents_dir(handle)?;
    settings_file(handle)?;
    catalogue_dir(handle)?;
    fonts_dir(handle)?;

    let bg_handle = handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::updater::cleanup_stale_files(&bg_handle);
        if let Err(e) = install_fonts(&bg_handle) {
            log::warn!("font install failed, falling back to system font: {e}");
        }
        #[cfg(target_os = "linux")]
        ensure_desktop_integration();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_skips_dev_builds_and_ephemeral_appimage_mounts() {
        assert!(!should_create_desktop_entry(
            Path::new("/home/user/Inskea/src-tauri/target/debug/inskea"),
            false
        ));
        assert!(!should_create_desktop_entry(
            Path::new("/home/user/Inskea/src-tauri/target/release/inskea"),
            false
        ));
        assert!(!should_create_desktop_entry(
            Path::new("/home/user/Inskea/src-tauri/target/x86_64-unknown-linux-gnu/release/inskea"),
            false
        ));
        assert!(!should_create_desktop_entry(
            Path::new("/tmp/.mount_InskeaXYZ/usr/bin/inskea"),
            false
        ));
        assert!(!should_create_desktop_entry(
            Path::new("/opt/inskea/inskea"),
            true
        ));
        assert!(should_create_desktop_entry(
            Path::new("/usr/local/bin/inskea"),
            false
        ));
        assert!(should_create_desktop_entry(
            Path::new("/home/user/.local/bin/inskea"),
            false
        ));
    }

    #[test]
    fn escapes_xdg_exec_arguments_per_spec() {
        assert_eq!(
            escape_xdg_exec_arg("/usr/local/bin/inskea").as_deref(),
            Some("\"/usr/local/bin/inskea\"")
        );
        assert_eq!(
            escape_xdg_exec_arg("/opt/My Apps/Inskea 100%/bin/inskea").as_deref(),
            Some("\"/opt/My Apps/Inskea 100%%/bin/inskea\"")
        );
        assert_eq!(
            escape_xdg_exec_arg(r#"/opt/a$b`c"d\e/inskea"#).as_deref(),
            Some(r#""/opt/a\\$b\\`c\\"d\\\\e/inskea""#)
        );
        assert_eq!(escape_xdg_exec_arg(""), None);
        assert_eq!(escape_xdg_exec_arg("/opt/bad\nline"), None);
        assert_eq!(escape_xdg_exec_arg("/opt/bad\0nul"), None);
    }

    #[test]
    fn copy_file_atomic_copies_cleanly_without_leaving_temp_files() {
        let dir = std::env::temp_dir().join(format!("inskea-copy-atomic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("bundled.ttf");
        let dest = dir.join("Cabin-Variable.ttf");
        fs::write(&src, b"font-bytes").unwrap();

        copy_file_atomic(&src, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"font-bytes");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn ensure_private_dir_restricts_unix_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("inskea-private-dir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        ensure_private_dir(&dir).unwrap();

        let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        fs::remove_dir_all(&dir).unwrap();
    }
}
