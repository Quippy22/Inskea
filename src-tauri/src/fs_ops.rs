use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use rayon::prelude::*;

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStat {
    pub modified_ms: u64,
    pub size_bytes: u64,
}

pub fn file_stat(path: &Path) -> Result<FileStat, String> {
    let meta = fs::metadata(path).map_err(|e| format!("failed to read metadata: {e}"))?;
    if !meta.is_file() {
        return Err("path is not a file".into());
    }
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Ok(FileStat {
        modified_ms,
        size_bytes: meta.len(),
    })
}

/// Thread-safe `(mtime_ms, size_bytes)` cache supporting single-lock batch lookups,
/// parallel `rayon` miss computation, and bounded entry eviction.
pub struct FileStatCache<V> {
    max_entries: usize,
    entries: Mutex<HashMap<PathBuf, (FileStat, V)>>,
}

impl<V> FileStatCache<V> {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub fn remove(&self, path: &Path) {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(path);
    }

    pub fn get_or_compute_batch<E, F>(
        &self,
        items: &[(PathBuf, FileStat)],
        compute: F,
    ) -> Result<Vec<V>, E>
    where
        V: Clone + Send,
        E: Send,
        F: Fn(&Path) -> Result<V, E> + Sync,
    {
        let mut out: Vec<Option<V>> = {
            let guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
            items
                .iter()
                .map(|(path, stat)| {
                    (stat.modified_ms != 0)
                        .then(|| guard.get(path))
                        .flatten()
                        .filter(|(cached, _)| cached == stat)
                        .map(|(_, val)| val.clone())
                })
                .collect()
        };

        let misses: Vec<usize> = out
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| slot.is_none().then_some(i))
            .collect();

        if !misses.is_empty() {
            let computed: Vec<(usize, V)> = if misses.len() >= 2 {
                misses
                    .par_iter()
                    .map(|&i| Ok((i, compute(&items[i].0)?)))
                    .collect::<Result<Vec<_>, E>>()?
            } else {
                misses
                    .iter()
                    .map(|&i| Ok((i, compute(&items[i].0)?)))
                    .collect::<Result<Vec<_>, E>>()?
            };

            let mut guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
            for (i, val) in computed {
                let (path, stat) = &items[i];
                if stat.modified_ms != 0 {
                    if guard.len() >= self.max_entries && !guard.contains_key(path) {
                        guard.clear();
                    }
                    guard.insert(path.clone(), (*stat, val.clone()));
                }
                out[i] = Some(val);
            }
        }

        Ok(out.into_iter().map(Option::unwrap).collect())
    }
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

/// Maximum image file size read into memory for canvas embedding (50 MiB).
pub const MAX_IMAGE_FILE_BYTES: u64 = 50 * 1024 * 1024;

/// Build a unique sibling temp path in the same directory as `path`.
pub fn temp_sibling_path(path: &Path) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .ok_or_else(|| "file path must have a parent directory".to_string())?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "file path must name a UTF-8 file".to_string())?;
    let id = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(parent.join(format!(".{name}.{}.{id}.tmp", std::process::id())))
}

/// Write a file through a sibling temp file so an interrupted save cannot
/// truncate the previous contents.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = temp_sibling_path(path)?;

    if let Err(e) = fs::write(&tmp, data) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed to write file: {e}"));
    }
    rename_replace(&tmp, path)
}

/// Rename `src` over `dest`, falling back to removing `dest` first only on Windows.
///
/// On Unix, `rename(2)` already atomically replaces an existing file at `dest`, so
/// deleting `dest` on a rename error (such as `EXDEV` or permission failures) would
/// destroy existing user data.
pub fn rename_replace(src: &Path, dest: &Path) -> Result<(), String> {
    match fs::rename(src, dest) {
        Ok(()) => Ok(()),
        Err(first_error) => {
            #[cfg(windows)]
            if dest.is_file() {
                let _ = fs::remove_file(dest);
                return fs::rename(src, dest).map_err(|e| {
                    let _ = fs::remove_file(src);
                    format!("failed to write file: {e}")
                });
            }
            let _ = fs::remove_file(src);
            Err(format!("failed to write file: {first_error}"))
        }
    }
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

/// Return `true` when `path` starts with a Windows drive prefix such as `C:/` or `C:\`.
pub fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

/// Decode a `file://` URI into a filesystem path (percent-decoding `%XX` escapes
/// and normalizing Windows drive-letter URIs like `file:///C:/...` -> `C:/...`).
/// Non-`file://` inputs are returned verbatim.
pub fn decode_file_uri(raw: &str) -> String {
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
        // UNC path such as `file://server/share/file.skea` -> `//server/share/file.skea`
        return format!("//{decoded}");
    }
    decoded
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

/// Run a blocking filesystem/I/O closure on Tauri's blocking pool with consistent error framing.
pub async fn run_blocking<T, F>(label: &'static str, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("{label} task failed: {e}"))?
}

#[tauri::command]
pub async fn save_file(path: String, content: String) -> Result<(), String> {
    run_blocking("save", move || {
        let path = validate_file_path(&path)?;
        write_atomic(&path, content.as_bytes())
    })
    .await
}

#[tauri::command]
pub async fn save_file_binary(path: String, data_base64: String) -> Result<(), String> {
    run_blocking("save", move || {
        use base64::Engine;

        let path = validate_file_path(&path)?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data_base64.as_bytes())
            .map_err(|e| format!("invalid binary payload: {e}"))?;
        write_atomic(&path, &bytes)
    })
    .await
}

#[tauri::command]
pub async fn load_skea(path: String) -> Result<String, String> {
    run_blocking("load", move || {
        let path = validate_file_path(&path)?;
        fs::read_to_string(path).map_err(|e| format!("failed to read file: {e}"))
    })
    .await
}

fn file_exists_sync(path: &str) -> bool {
    validate_file_path(path)
        .map(|p| p.is_file())
        .unwrap_or(false)
}

#[tauri::command]
pub async fn file_exists(path: String) -> bool {
    tauri::async_runtime::spawn_blocking(move || file_exists_sync(&path))
        .await
        .unwrap_or(false)
}

fn read_image_data_with_limit(path: &str, max_bytes: u64) -> Result<String, String> {
    use base64::Engine;
    use std::io::Read;

    let path = validate_file_path(path)?;
    let mime = image_mime(&path).ok_or_else(|| {
        "unsupported image type (expected PNG, JPEG, GIF, WebP, SVG, BMP, or AVIF)".to_string()
    })?;
    let meta = fs::metadata(&path).map_err(|e| format!("failed to read image: {e}"))?;
    if meta.len() > max_bytes {
        return Err(format!(
            "image file exceeds maximum supported size ({} bytes)",
            max_bytes
        ));
    }
    let file = fs::File::open(&path).map_err(|e| format!("failed to read image: {e}"))?;
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(max_bytes as usize));
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("failed to read image: {e}"))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!(
            "image file exceeds maximum supported size ({} bytes)",
            max_bytes
        ));
    }
    // Pre-allocate a single buffer for the full `data:{mime};base64,<payload>` URL
    // so base64 encoding does not allocate a separate temporary String before formatting.
    let encoded_len = base64::encoded_len(bytes.len(), true).unwrap_or(0);
    let prefix_len = "data:".len() + mime.len() + ";base64,".len();
    let mut out = String::with_capacity(prefix_len + encoded_len);
    out.push_str("data:");
    out.push_str(mime);
    out.push_str(";base64,");
    base64::engine::general_purpose::STANDARD.encode_string(&bytes, &mut out);
    drop(bytes);
    Ok(out)
}

/// Read an image file and return it as a data URL the canvas can render.
#[tauri::command]
pub async fn read_image_data(path: String) -> Result<String, String> {
    run_blocking("image read", move || {
        read_image_data_with_limit(&path, MAX_IMAGE_FILE_BYTES)
    })
    .await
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
        assert!(!file_exists_sync("drawing.skea"));
        assert!(!file_exists_sync("/nonexistent/file/path/test.skea"));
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
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("drawing.skea");

        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rename_replace_preserves_destination_when_rename_fails() {
        let dir = std::env::temp_dir().join(format!("inskea-rename-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("important.skea");
        let missing_src = dir.join("does-not-exist.tmp");
        std::fs::write(&dest, b"keep-me").unwrap();

        let result = rename_replace(&missing_src, &dest);
        assert!(result.is_err());
        #[cfg(not(windows))]
        assert_eq!(
            std::fs::read(&dest).unwrap(),
            b"keep-me",
            "failed rename_replace must not delete existing destination on Unix"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn read_image_data_enforces_size_limit() {
        let dir = std::env::temp_dir().join(format!("inskea-img-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("sample.png");
        std::fs::write(&img, vec![0u8; 64]).unwrap();

        let path_str = img.to_str().unwrap();
        let data_url = read_image_data_with_limit(path_str, 64).unwrap();
        assert!(data_url.starts_with("data:image/png;base64,"));
        assert_eq!(data_url.len(), "data:image/png;base64,".len() + 88);
        assert!(read_image_data_with_limit(path_str, 63).is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn decodes_file_uris_with_percent_encoding_and_windows_drives() {
        assert_eq!(
            decode_file_uri("/tmp/plain%20path.skea"),
            "/tmp/plain%20path.skea"
        );
        assert_eq!(
            decode_file_uri("file:///tmp/my%20drawing.skea"),
            "/tmp/my drawing.skea"
        );
        assert_eq!(
            decode_file_uri("file:///tmp/caf%C3%A9.skea"),
            "/tmp/café.skea"
        );
        assert_eq!(
            decode_file_uri("file://localhost/home/user/board%201.skea"),
            "/home/user/board 1.skea"
        );
        assert_eq!(
            decode_file_uri("file:///C:/Users/Alice%20Smith/plan.skea"),
            "C:/Users/Alice Smith/plan.skea"
        );
        assert_eq!(
            decode_file_uri("FILE:///d%3A/Drawings/plan.skea"),
            "d:/Drawings/plan.skea"
        );
        assert_eq!(
            decode_file_uri("file://fileserver/share/my%20doc.skea"),
            "//fileserver/share/my doc.skea"
        );
        assert_eq!(
            decode_file_uri("file:///tmp/100%ZZ.skea"),
            "/tmp/100%ZZ.skea"
        );
    }
}
