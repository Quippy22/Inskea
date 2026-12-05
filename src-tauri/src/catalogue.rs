use std::fs;
use std::path::PathBuf;

use crate::fs_ops::{has_extension, open_folder_in_file_manager, remove_if_exists, write_atomic};
use crate::setup;

/// Snippet ids become file names, so they must not contain path separators.
pub fn validate_snippet_id(id: &str) -> Result<(), String> {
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
pub async fn list_catalogue_snippets(app_handle: tauri::AppHandle) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = setup::catalogue_dir(&app_handle)?;
        let entries = fs::read_dir(&dir).map_err(|e| format!("failed to read catalogue: {e}"))?;
        let mut paths: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| has_extension(path, "json"))
            .collect();
        paths.sort();
        Ok(paths
            .into_iter()
            .filter_map(|path| fs::read_to_string(path).ok())
            .collect())
    })
    .await
    .map_err(|e| format!("catalogue task failed: {e}"))?
}

#[tauri::command]
pub async fn save_catalogue_snippet(
    app_handle: tauri::AppHandle,
    id: String,
    content: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = catalogue_file(&app_handle, &id)?;
        write_atomic(&path, content.as_bytes())
    })
    .await
    .map_err(|e| format!("catalogue task failed: {e}"))?
}

#[tauri::command]
pub async fn delete_catalogue_snippet(
    app_handle: tauri::AppHandle,
    id: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = catalogue_file(&app_handle, &id)?;
        remove_if_exists(&path, "snippet")
    })
    .await
    .map_err(|e| format!("catalogue task failed: {e}"))?
}

/// Show the global catalogue folder in the system file manager.
#[tauri::command]
pub async fn open_catalogue_dir(app_handle: tauri::AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = setup::catalogue_dir(&app_handle)?;
        open_folder_in_file_manager(&dir)
    })
    .await
    .map_err(|e| format!("catalogue task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::validate_snippet_id;

    #[test]
    fn snippet_ids_are_safe_file_names() {
        assert!(validate_snippet_id("my-shape_2").is_ok());
        assert!(validate_snippet_id("").is_err());
        assert!(validate_snippet_id("../escape").is_err());
        assert!(validate_snippet_id("with/slash").is_err());
        assert!(validate_snippet_id("spaces here").is_err());
    }
}
