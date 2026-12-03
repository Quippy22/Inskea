use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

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

/// Write a file through a sibling temp file so an interrupted save cannot
/// truncate the previous contents.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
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
    rename_replace(&tmp, path)
}

/// Rename `src` over `dest`, falling back to removing `dest` first on Windows.
pub fn rename_replace(src: &Path, dest: &Path) -> Result<(), String> {
    if let Err(first_error) = fs::rename(src, dest) {
        if dest.exists() {
            let _ = fs::remove_file(dest);
            fs::rename(src, dest).map_err(|e| {
                let _ = fs::remove_file(src);
                format!("failed to write file: {e}")
            })
        } else {
            let _ = fs::remove_file(src);
            Err(format!("failed to write file: {first_error}"))
        }
    } else {
        Ok(())
    }
}

pub fn has_extension(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(expected))
}

pub fn remove_if_exists(path: &Path, label: &str) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("failed to delete {label}: {error}")),
    }
}

fn validate_absolute_no_parent(path: &Path, kind: &str) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!("{kind} path must be absolute"));
    }
    if path
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err(format!(
            "{kind} path cannot contain parent-directory components"
        ));
    }
    Ok(())
}

pub fn validate_file_path(path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if path.as_os_str().is_empty() {
        return Err("file path cannot be empty".into());
    }
    validate_absolute_no_parent(&path, "file")?;
    if path.file_name().is_none() {
        return Err("file path must name a file".into());
    }
    Ok(path)
}

pub fn validate_dir_path(dir: &str) -> Result<PathBuf, String> {
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return Err("directory path cannot be empty".into());
    }
    let path = PathBuf::from(trimmed);
    validate_absolute_no_parent(&path, "directory")?;
    Ok(path)
}

pub fn open_folder_in_file_manager(dir: &Path) -> Result<(), String> {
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

/// The MIME type for a supported image path, or `None` for other files.
pub fn image_mime(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    IMAGE_MIME_TYPES
        .iter()
        .find(|(name, _)| *name == extension)
        .map(|(_, mime)| *mime)
}

#[tauri::command]
pub async fn save_file(path: String, content: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = validate_file_path(&path)?;
        write_atomic(&path, content.as_bytes())
    })
    .await
    .map_err(|e| format!("save task failed: {e}"))?
}

#[tauri::command]
pub async fn save_file_binary(path: String, data_base64: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        use base64::Engine;

        let path = validate_file_path(&path)?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data_base64.as_bytes())
            .map_err(|e| format!("invalid binary payload: {e}"))?;
        write_atomic(&path, &bytes)
    })
    .await
    .map_err(|e| format!("save task failed: {e}"))?
}

#[tauri::command]
pub async fn load_skea(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = validate_file_path(&path)?;
        fs::read_to_string(path).map_err(|e| format!("failed to read file: {e}"))
    })
    .await
    .map_err(|e| format!("load task failed: {e}"))?
}

#[tauri::command]
pub fn file_exists(path: String) -> bool {
    validate_file_path(&path)
        .map(|p| p.is_file())
        .unwrap_or(false)
}

/// Read an image file and return it as a data URL the canvas can render.
#[tauri::command]
pub async fn read_image_data(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use base64::Engine;

        let path = validate_file_path(&path)?;
        let mime = image_mime(&path).ok_or_else(|| {
            "unsupported image type (expected PNG, JPEG, GIF, WebP, SVG, BMP, or AVIF)".to_string()
        })?;
        let bytes = fs::read(path).map_err(|e| format!("failed to read image: {e}"))?;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        Ok(format!("data:{mime};base64,{data}"))
    })
    .await
    .map_err(|e| format!("image read task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn dir_paths_must_be_absolute_without_parent_traversal() {
        assert!(validate_dir_path("").is_err());
        assert!(validate_dir_path("relative/dir").is_err());
        assert!(validate_dir_path("/tmp/../other").is_err());
        assert!(validate_dir_path("/tmp/inskea").is_ok());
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
}
