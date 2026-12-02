//! Pure data models, sorting, filtering, grid navigation, and formatting helpers
//! for the desktop Main Menu.

use crate::tauri_bridge::{CanvasFileEntry, CanvasMetadataStore};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanvasCardData {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub last_opened_ms: Option<u64>,
    pub element_count: usize,
    pub pinned: bool,
    pub custom_preview_path: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct CardContextMenu {
    pub path: String,
    pub name: String,
    pub pinned: bool,
    pub has_custom_preview: bool,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDelete {
    pub path: String,
    pub name: String,
    pub pinned: bool,
    pub last_opened_ms: Option<u64>,
    pub custom_preview_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedCanvasUndo {
    pub id: u64,
    pub path: String,
    pub name: String,
    pub content: String,
    pub pinned: bool,
    pub last_opened_ms: Option<u64>,
    pub custom_preview_path: Option<String>,
    pub was_open_doc: bool,
    pub doc_generation: u32,
}

pub fn build_sorted_cards(
    entries: Vec<CanvasFileEntry>,
    meta: &CanvasMetadataStore,
) -> Vec<CanvasCardData> {
    let pinned_set: HashSet<&str> = meta.pinned.iter().map(String::as_str).collect();
    let mut cards: Vec<CanvasCardData> = entries
        .into_iter()
        .map(|entry| {
            let pinned = pinned_set.contains(entry.path.as_str());
            let last_opened_ms = meta.last_opened_ms.get(&entry.path).copied();
            let custom_preview_path = meta.custom_previews.get(&entry.path).cloned();
            CanvasCardData {
                path: entry.path,
                name: entry.name,
                size_bytes: entry.size_bytes,
                modified_ms: entry.modified_ms,
                last_opened_ms,
                element_count: entry.element_count,
                pinned,
                custom_preview_path,
            }
        })
        .collect();
    sort_cards(&mut cards);
    cards
}

pub fn sort_cards(cards: &mut [CanvasCardData]) {
    cards.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| {
                let a_recent = a.last_opened_ms.unwrap_or(0).max(a.modified_ms);
                let b_recent = b.last_opened_ms.unwrap_or(0).max(b.modified_ms);
                b_recent.cmp(&a_recent)
            })
            .then_with(|| a.name.cmp(&b.name))
    });
}

pub fn quick_open_target(cards: &[CanvasCardData], slot: usize) -> Option<&str> {
    cards.get(slot).map(|c| c.path.as_str())
}

pub fn filter_cards(
    entries: &[CanvasCardData],
    query: &str,
    pinned_only: bool,
) -> Vec<(usize, CanvasCardData)> {
    let q = query.trim().to_ascii_lowercase();
    entries
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            (!pinned_only || c.pinned) && (q.is_empty() || c.name.to_ascii_lowercase().contains(&q))
        })
        .map(|(i, c)| (i, c.clone()))
        .collect()
}

pub fn step_grid_selection(
    paths: &[String],
    current: Option<&str>,
    dx: isize,
    dy: isize,
    cols: usize,
) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let cols = cols.max(1) as isize;
    let cur_idx = current.and_then(|p| paths.iter().position(|item| item == p));
    let next_idx = match cur_idx {
        None => 0,
        Some(idx) => {
            let delta = dx + dy * cols;
            (idx as isize + delta).clamp(0, paths.len() as isize - 1) as usize
        }
    };
    paths.get(next_idx).cloned()
}

pub fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        let kb = (bytes as f64 / 1024.0).round() as u64;
        format!("{kb} KB")
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn format_relative_time(ts_ms: u64, now_ms: u64) -> String {
    if ts_ms == 0 || now_ms <= ts_ms {
        return "Just now".to_string();
    }
    let secs = (now_ms - ts_ms) / 1000;
    if secs < 60 {
        "Just now".to_string()
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else if secs < 86_400 * 30 {
        format!("{}d ago", secs / 86_400)
    } else {
        format!("{}mo ago", secs / (86_400 * 30))
    }
}

pub(super) fn current_epoch_ms() -> u64 {
    js_sys::Date::now() as u64
}
