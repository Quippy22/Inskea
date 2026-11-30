//! Minimalist desktop Main Menu (home screen) displaying canvas previews
//! from the active save directory, quick-open slots, pins, metadata, and
//! collapsible extended settings.

use crate::canvas::settings::{CanvasSettings, Theme};
use crate::document::{DocContext, PendingAction, RequestAction};
use crate::model::Scene;
use crate::skea;
use crate::tauri_bridge::{self, CanvasFileEntry, CanvasMetadataStore};
use crate::ui::components::{IconButton, SegmentedControl};
use crate::ui::settings::{resolve_default_dir, set_active_save_dir};
use crate::ui::{export, file_ops, icon, notify, styles};
use leptos::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

static NEXT_UNDO_ID: AtomicU64 = AtomicU64::new(1);

const THUMB_MAX_W: u32 = 480;
const THUMB_MAX_H: u32 = 300;

thread_local! {
    /// Cached reduced-resolution PNG data URLs keyed by `(path, modified_ms, theme_attr)`.
    static THUMB_CACHE: std::cell::RefCell<HashMap<(String, u64, &'static str), String>> =
        std::cell::RefCell::new(HashMap::new());
    /// Cached custom cover image data URLs keyed by `(canvas_path, image_path)`.
    static COVER_CACHE: std::cell::RefCell<HashMap<(String, String), String>> =
        std::cell::RefCell::new(HashMap::new());
}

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
struct CardContextMenu {
    path: String,
    name: String,
    pinned: bool,
    has_custom_preview: bool,
    x: f64,
    y: f64,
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

#[derive(Clone)]
pub struct MainMenuContext {
    pub open: RwSignal<bool>,
    pub settings_open: RwSignal<bool>,
    pub entries: RwSignal<Vec<CanvasCardData>>,
    pub loading: RwSignal<bool>,
    pub effective_dir: RwSignal<String>,
    pub search_query: RwSignal<String>,
    pub pinned_only: RwSignal<bool>,
    pub doc: DocContext,
    pub request_action: RequestAction,
    pub settings: RwSignal<CanvasSettings>,
    pub save_dir: RwSignal<Option<String>>,
    pub theme_open: RwSignal<bool>,
    pub shortcuts_open: RwSignal<bool>,
    pub whats_new_open: RwSignal<bool>,
    pub thumbnails: RwSignal<HashMap<String, String>>,
    pub failed_thumbs: RwSignal<HashSet<String>>,
    refresh_gen: RwSignal<u64>,
    menu: RwSignal<Option<CardContextMenu>>,
    pub pending_delete: RwSignal<Option<PendingDelete>>,
    pub delete_undo: RwSignal<Option<DeletedCanvasUndo>>,
    pub selected_path: RwSignal<Option<String>>,
    pub focus_search_gen: RwSignal<u64>,
    renaming_path: RwSignal<Option<String>>,
    rename_draft: RwSignal<String>,
}

impl MainMenuContext {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        open: RwSignal<bool>,
        doc: DocContext,
        request_action: RequestAction,
        settings: RwSignal<CanvasSettings>,
        save_dir: RwSignal<Option<String>>,
        theme_open: RwSignal<bool>,
        shortcuts_open: RwSignal<bool>,
        whats_new_open: RwSignal<bool>,
    ) -> Self {
        Self {
            open,
            settings_open: create_rw_signal(false),
            entries: create_rw_signal(Vec::new()),
            loading: create_rw_signal(false),
            effective_dir: create_rw_signal(String::new()),
            search_query: create_rw_signal(String::new()),
            pinned_only: create_rw_signal(false),
            doc,
            request_action,
            settings,
            save_dir,
            theme_open,
            shortcuts_open,
            whats_new_open,
            thumbnails: create_rw_signal(HashMap::new()),
            failed_thumbs: create_rw_signal(HashSet::new()),
            refresh_gen: create_rw_signal(0),
            menu: create_rw_signal(None),
            pending_delete: create_rw_signal(None),
            delete_undo: create_rw_signal(None),
            selected_path: create_rw_signal(None),
            focus_search_gen: create_rw_signal(0),
            renaming_path: create_rw_signal(None),
            rename_draft: create_rw_signal(String::new()),
        }
    }

    pub fn close_menu(&self) {
        self.menu.set(None);
        self.pending_delete.set(None);
        self.renaming_path.set(None);
        self.selected_path.set(None);
        self.settings_open.set(false);
        self.open.set(false);
    }

    pub fn focus_search(&self) {
        self.focus_search_gen.update(|g| *g = g.wrapping_add(1));
    }

    pub fn has_blocking_sub_overlay(&self) -> bool {
        self.settings_open.get_untracked()
            || self.menu.get_untracked().is_some()
            || self.pending_delete.get_untracked().is_some()
            || self.renaming_path.get_untracked().is_some()
    }

    fn visible_cards_untracked(&self) -> Vec<CanvasCardData> {
        let q = self.search_query.get_untracked();
        let only_pinned = self.pinned_only.get_untracked();
        self.entries
            .with_untracked(|list| filter_cards(list, &q, only_pinned))
            .into_iter()
            .map(|(_, c)| c)
            .collect()
    }

    pub fn navigate_grid(&self, dx: isize, dy: isize) {
        let cards = self.visible_cards_untracked();
        let paths: Vec<String> = cards.into_iter().map(|c| c.path).collect();
        let width = crate::util::window_size().x;
        let cols = if width >= 1024.0 {
            3
        } else if width >= 640.0 {
            2
        } else {
            1
        };
        let next = self
            .selected_path
            .with_untracked(|cur| step_grid_selection(&paths, cur.as_deref(), dx, dy, cols));
        if next.is_some() {
            self.selected_path.set(next);
        }
    }

    pub fn open_selected(&self) {
        let cards = self.visible_cards_untracked();
        let target = self
            .selected_path
            .get_untracked()
            .and_then(|sel| cards.iter().find(|c| c.path == sel).map(|c| c.path.clone()))
            .or_else(|| cards.first().map(|c| c.path.clone()));
        if let Some(path) = target {
            self.open_canvas(path);
        }
    }

    pub fn rename_selected(&self) {
        let cards = self.visible_cards_untracked();
        let Some(sel) = self.selected_path.get_untracked() else {
            return;
        };
        if let Some(card) = cards.into_iter().find(|c| c.path == sel) {
            self.begin_rename(card.path, card.name);
        }
    }

    pub fn delete_selected(&self) {
        let cards = self.visible_cards_untracked();
        let Some(sel) = self.selected_path.get_untracked() else {
            return;
        };
        if let Some(card) = cards.into_iter().find(|c| c.path == sel) {
            self.request_delete(card.path, card.name);
        }
    }

    /// Dismiss the card context menu if open; returns `true` when one was active.
    pub fn dismiss_card_menu(&self) -> bool {
        if self.menu.get_untracked().is_some() {
            self.menu.set(None);
            true
        } else {
            false
        }
    }

    /// Fetch the save directory's `.skea` files, metadata, and generate low-res board thumbnails.
    pub fn refresh(&self) {
        if !tauri_bridge::is_tauri() {
            return;
        }
        let gen = self.refresh_gen.get_untracked().wrapping_add(1);
        self.refresh_gen.set(gen);
        let ctx = self.clone();
        ctx.loading.set(true);
        spawn_local(async move {
            let dir_override = ctx.save_dir.get_untracked();
            set_active_save_dir(dir_override.clone());
            let resolved_dir = match dir_override
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty())
            {
                Some(d) => d.to_string(),
                None => tauri_bridge::get_documents_dir().await.unwrap_or_default(),
            };
            if ctx.refresh_gen.get_untracked() != gen {
                return;
            }
            ctx.effective_dir.set(resolved_dir);

            let files_res = tauri_bridge::list_canvases(dir_override.as_deref()).await;
            let meta = tauri_bridge::load_canvas_meta().await.unwrap_or_default();
            if ctx.refresh_gen.get_untracked() != gen {
                return;
            }

            match files_res {
                Ok(raw_entries) => {
                    let (cards, scenes) = build_cards_and_scenes(raw_entries, &meta);
                    let theme = ctx.settings.get_untracked().theme;
                    ctx.entries.set(cards.clone());
                    ctx.loading.set(false);
                    ctx.populate_thumbnails(cards, scenes, theme, gen);
                }
                Err(err) => {
                    ctx.loading.set(false);
                    notify::error(
                        ctx.doc.notifications,
                        format!("Could not list canvases: {err}"),
                    );
                }
            }
        });
    }

    fn populate_thumbnails(
        &self,
        cards: Vec<CanvasCardData>,
        mut scenes: HashMap<String, Scene>,
        theme: Theme,
        gen: u64,
    ) {
        let thumbnails = self.thumbnails;
        let failed_thumbs = self.failed_thumbs;
        let refresh_gen = self.refresh_gen;
        let menu_open = self.open;
        spawn_local(async move {
            let is_current = || refresh_gen.get_untracked() == gen && menu_open.get_untracked();
            if !is_current() {
                return;
            }

            let valid_rendered: HashSet<String> = cards
                .iter()
                .filter(|c| c.element_count > 0 || c.custom_preview_path.is_some())
                .map(|c| c.path.clone())
                .collect();
            thumbnails.update(|map| {
                map.retain(|path, _| valid_rendered.contains(path));
            });
            failed_thumbs.update(|set| set.clear());

            let mut initial = HashMap::new();
            let mut to_render = Vec::new();

            for card in cards {
                if !is_current() {
                    return;
                }
                if let Some(custom_path) = card.custom_preview_path.clone() {
                    let cover_key = (card.path.clone(), custom_path.clone());
                    if let Some(cached) = COVER_CACHE.with(|c| c.borrow().get(&cover_key).cloned())
                    {
                        initial.insert(card.path.clone(), cached);
                        continue;
                    }
                    if let Ok(data_url) = tauri_bridge::read_image_data(&custom_path).await {
                        COVER_CACHE.with(|c| {
                            c.borrow_mut().insert(cover_key, data_url.clone());
                        });
                        initial.insert(card.path.clone(), data_url);
                        continue;
                    }
                }
                let cache_key = (card.path.clone(), card.modified_ms, theme.attr());
                if let Some(cached) = THUMB_CACHE.with(|c| c.borrow().get(&cache_key).cloned()) {
                    initial.insert(card.path.clone(), cached);
                } else if card.element_count > 0 {
                    to_render.push(card);
                }
            }

            if !is_current() {
                return;
            }
            if !initial.is_empty() {
                thumbnails.update(|map| {
                    map.extend(initial);
                });
            }

            for card in to_render {
                if !is_current() {
                    return;
                }
                let Some(scene) = scenes.remove(&card.path) else {
                    failed_thumbs.update(|set| {
                        set.insert(card.path.clone());
                    });
                    continue;
                };
                let rendered = export::render_scene_thumbnail_data_url(
                    &scene,
                    theme,
                    THUMB_MAX_W,
                    THUMB_MAX_H,
                )
                .await;
                if !is_current() {
                    return;
                }
                if let Some(data_url) = rendered {
                    let cache_key = (card.path.clone(), card.modified_ms, theme.attr());
                    THUMB_CACHE.with(|c| {
                        c.borrow_mut().insert(cache_key, data_url.clone());
                    });
                    thumbnails.update(|map| {
                        map.insert(card.path.clone(), data_url);
                    });
                } else {
                    failed_thumbs.update(|set| {
                        set.insert(card.path.clone());
                    });
                }
            }
        });
    }

    pub fn open_canvas(&self, path: String) {
        if self.doc.saved_path.get_untracked().as_deref() == Some(path.as_str()) {
            self.close_menu();
            return;
        }
        let ctx = self.clone();
        (self.request_action)(PendingAction {
            label: "open another drawing",
            run: Rc::new(move || {
                ctx.close_menu();
                file_ops::open_path(ctx.doc.clone(), path.clone());
            }),
        });
    }

    pub fn create_new_canvas(&self) {
        let ctx = self.clone();
        (self.request_action)(PendingAction {
            label: "start a new drawing",
            run: Rc::new(move || {
                ctx.close_menu();
                file_ops::file_new(ctx.doc.clone());
            }),
        });
    }

    pub fn open_file_dialog(&self) {
        let ctx = self.clone();
        (self.request_action)(PendingAction {
            label: "open another drawing",
            run: Rc::new(move || {
                ctx.close_menu();
                file_ops::file_open(ctx.doc.clone());
            }),
        });
    }

    /// Quick-open slot `0`, `1`, or `2` (`Ctrl+1`, `Ctrl+2`, `Ctrl+3`).
    pub fn open_quick_slot(&self, slot: usize) {
        if !tauri_bridge::is_tauri() {
            return;
        }
        if self.open.get_untracked() {
            let cached = self.entries.get_untracked();
            if !cached.is_empty() {
                if let Some(path) = quick_open_target(&cached, slot) {
                    self.open_canvas(path.to_string());
                } else {
                    notify::info(
                        self.doc.notifications,
                        format!("No canvas in quick-open slot {}", slot + 1),
                    );
                }
                return;
            }
        }

        let ctx = self.clone();
        spawn_local(async move {
            let dir_override = ctx.save_dir.get_untracked();
            let Ok(raw_entries) = tauri_bridge::list_canvases(dir_override.as_deref()).await else {
                return;
            };
            let meta = tauri_bridge::load_canvas_meta().await.unwrap_or_default();
            let cards = build_sorted_cards(raw_entries, &meta);
            if let Some(path) = quick_open_target(&cards, slot) {
                ctx.open_canvas(path.to_string());
            } else {
                notify::info(
                    ctx.doc.notifications,
                    format!("No canvas in quick-open slot {}", slot + 1),
                );
            }
        });
    }

    pub fn toggle_pin(&self, path: String, currently_pinned: bool) {
        let ctx = self.clone();
        spawn_local(async move {
            match tauri_bridge::set_canvas_pinned(&path, !currently_pinned).await {
                Ok(meta) => {
                    ctx.entries.update(|list| {
                        for item in list.iter_mut() {
                            item.pinned = meta.pinned.iter().any(|p| p == &item.path);
                        }
                        sort_cards(list);
                    });
                }
                Err(e) => {
                    notify::error(ctx.doc.notifications, format!("Could not update pin: {e}"))
                }
            }
        });
    }

    pub fn choose_custom_preview(&self, canvas_path: String) {
        let ctx = self.clone();
        spawn_local(async move {
            let dir = resolve_default_dir().await;
            let Some(img_path) = tauri_bridge::pick_image_path(dir.as_deref()).await else {
                return;
            };
            match tauri_bridge::set_canvas_custom_preview(&canvas_path, Some(&img_path)).await {
                Ok(_) => {
                    COVER_CACHE.with(|c| {
                        c.borrow_mut().retain(|(p, _), _| p != &canvas_path);
                    });
                    if let Ok(data_url) = tauri_bridge::read_image_data(&img_path).await {
                        COVER_CACHE.with(|c| {
                            c.borrow_mut()
                                .insert((canvas_path.clone(), img_path.clone()), data_url.clone());
                        });
                        ctx.thumbnails.update(|map| {
                            map.insert(canvas_path.clone(), data_url);
                        });
                    }
                    ctx.entries.update(|list| {
                        if let Some(card) = list.iter_mut().find(|c| c.path == canvas_path) {
                            card.custom_preview_path = Some(img_path);
                        }
                    });
                }
                Err(e) => notify::error(ctx.doc.notifications, format!("Could not set cover: {e}")),
            }
        });
    }

    pub fn clear_custom_preview(&self, canvas_path: String) {
        let ctx = self.clone();
        spawn_local(async move {
            if let Err(e) = tauri_bridge::set_canvas_custom_preview(&canvas_path, None).await {
                notify::error(ctx.doc.notifications, format!("Could not reset cover: {e}"));
                return;
            }
            COVER_CACHE.with(|c| {
                c.borrow_mut().retain(|(p, _), _| p != &canvas_path);
            });
            ctx.thumbnails.update(|map| {
                map.remove(&canvas_path);
            });
            ctx.refresh();
        });
    }

    pub fn request_delete(&self, path: String, name: String) {
        self.menu.set(None);
        let card = self
            .entries
            .with_untracked(|list| list.iter().find(|c| c.path == path).cloned());
        self.pending_delete.set(Some(PendingDelete {
            path,
            name,
            pinned: card.as_ref().is_some_and(|c| c.pinned),
            last_opened_ms: card.as_ref().and_then(|c| c.last_opened_ms),
            custom_preview_path: card.and_then(|c| c.custom_preview_path),
        }));
    }

    pub fn confirm_delete(&self) {
        let Some(pending) = self.pending_delete.get_untracked() else {
            return;
        };
        self.pending_delete.set(None);
        let ctx = self.clone();
        spawn_local(async move {
            let content = tauri_bridge::load_skea(&pending.path).await.ok();
            if let Err(e) = tauri_bridge::delete_canvas(&pending.path).await {
                notify::error(
                    ctx.doc.notifications,
                    format!("Could not delete {}: {e}", pending.name),
                );
                return;
            }
            let was_open_doc =
                ctx.doc.saved_path.get_untracked().as_deref() == Some(pending.path.as_str());
            let doc_generation = ctx.doc.generation_now();
            if was_open_doc {
                ctx.doc.saved_path.set(None);
            }
            ctx.entries
                .update(|list| list.retain(|c| c.path != pending.path));
            ctx.thumbnails.update(|map| {
                map.remove(&pending.path);
            });
            COVER_CACHE.with(|c| {
                c.borrow_mut().retain(|(p, _), _| p != &pending.path);
            });

            if let Some(content) = content {
                let id = NEXT_UNDO_ID.fetch_add(1, Ordering::Relaxed);
                ctx.delete_undo.set(Some(DeletedCanvasUndo {
                    id,
                    path: pending.path,
                    name: pending.name,
                    content,
                    pinned: pending.pinned,
                    last_opened_ms: pending.last_opened_ms,
                    custom_preview_path: pending.custom_preview_path,
                    was_open_doc,
                    doc_generation,
                }));
                let delete_undo = ctx.delete_undo;
                set_timeout(
                    move || {
                        delete_undo.update(|cur| {
                            if cur.as_ref().is_some_and(|u| u.id == id) {
                                *cur = None;
                            }
                        });
                    },
                    Duration::from_secs(5),
                );
            } else {
                notify::info(ctx.doc.notifications, format!("Deleted {}", pending.name));
            }
        });
    }

    pub fn undo_delete(&self) {
        let Some(undo) = self.delete_undo.get_untracked() else {
            return;
        };
        self.delete_undo.set(None);
        let ctx = self.clone();
        spawn_local(async move {
            if let Err(e) = tauri_bridge::save_file(&undo.path, &undo.content).await {
                notify::error(
                    ctx.doc.notifications,
                    format!("Could not restore {}: {e}", undo.name),
                );
                return;
            }
            if let Err(e) = tauri_bridge::restore_canvas_meta(
                &undo.path,
                undo.pinned,
                undo.last_opened_ms,
                undo.custom_preview_path.as_deref(),
            )
            .await
            {
                notify::error(
                    ctx.doc.notifications,
                    format!("Restored {} without metadata: {e}", undo.name),
                );
            }
            if undo.was_open_doc
                && ctx.doc.saved_path.get_untracked().is_none()
                && ctx.doc.generation_now() == undo.doc_generation
            {
                ctx.doc.saved_path.set(Some(undo.path.clone()));
            }
            ctx.refresh();
        });
    }

    pub fn begin_rename(&self, path: String, current_name: String) {
        self.menu.set(None);
        self.rename_draft.set(current_name);
        self.renaming_path.set(Some(path));
    }

    pub fn commit_rename(&self) {
        let Some(old_path) = self.renaming_path.get_untracked() else {
            return;
        };
        let draft = self.rename_draft.get_untracked().trim().to_string();
        self.renaming_path.set(None);
        if draft.is_empty() {
            return;
        }
        let ctx = self.clone();
        spawn_local(async move {
            match tauri_bridge::rename_canvas(&old_path, &draft).await {
                Ok(new_path) => {
                    COVER_CACHE.with(|c| {
                        c.borrow_mut().retain(|(p, _), _| p != &old_path);
                    });
                    if ctx.doc.saved_path.get_untracked().as_deref() == Some(old_path.as_str()) {
                        ctx.doc.saved_path.set(Some(new_path));
                    }
                    ctx.refresh();
                }
                Err(e) => notify::error(ctx.doc.notifications, format!("Could not rename: {e}")),
            }
        });
    }

    pub fn change_save_dir(&self) {
        let ctx = self.clone();
        spawn_local(async move {
            let current = resolve_default_dir().await;
            if let Some(chosen) = tauri_bridge::pick_directory(current.as_deref()).await {
                ctx.save_dir.set(Some(chosen));
                ctx.refresh();
            }
        });
    }

    pub fn reset_save_dir(&self) {
        self.save_dir.set(None);
        self.refresh();
    }
}

// ── Pure Metadata, Sorting & Formatting Helpers ────────────────────────────

fn build_cards_and_scenes(
    entries: Vec<CanvasFileEntry>,
    meta: &CanvasMetadataStore,
) -> (Vec<CanvasCardData>, HashMap<String, Scene>) {
    let mut scenes = HashMap::new();
    let mut cards: Vec<CanvasCardData> = entries
        .into_iter()
        .map(|entry| {
            let element_count = match skea::load_from_str(&entry.content) {
                Ok(scene) => {
                    let count = scene.element_count();
                    if count > 0 {
                        scenes.insert(entry.path.clone(), scene);
                    }
                    count
                }
                Err(_) => 0,
            };
            let pinned = meta.pinned.iter().any(|p| p == &entry.path);
            let last_opened_ms = meta.last_opened_ms.get(&entry.path).copied();
            let custom_preview_path = meta.custom_previews.get(&entry.path).cloned();
            CanvasCardData {
                path: entry.path,
                name: entry.name,
                size_bytes: entry.size_bytes,
                modified_ms: entry.modified_ms,
                last_opened_ms,
                element_count,
                pinned,
                custom_preview_path,
            }
        })
        .collect();
    sort_cards(&mut cards);
    (cards, scenes)
}

pub fn build_sorted_cards(
    entries: Vec<CanvasFileEntry>,
    meta: &CanvasMetadataStore,
) -> Vec<CanvasCardData> {
    build_cards_and_scenes(entries, meta).0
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

fn current_epoch_ms() -> u64 {
    js_sys::Date::now() as u64
}

fn focus_and_select_input(input_ref: NodeRef<leptos::html::Input>) {
    fn try_focus(input_ref: NodeRef<leptos::html::Input>, mut attempts: u32) {
        if let Some(el) = input_ref.get_untracked() {
            let _ = el.focus();
            el.select();
        } else if attempts < 10 {
            attempts += 1;
            leptos::leptos_dom::helpers::request_animation_frame(move || {
                try_focus(input_ref, attempts)
            });
        }
    }
    leptos::leptos_dom::helpers::request_animation_frame(move || try_focus(input_ref, 0));
}

// ── Top-Left Canvas Trigger Button ─────────────────────────────────────────

/// Minimalist top-left button on the canvas to enter the desktop Main Menu.
/// Hidden in browser builds where local canvas directories do not exist.
#[component]
pub fn MainMenuButton(context: MainMenuContext) -> impl IntoView {
    if !tauri_bridge::is_tauri() {
        return view! {}.into_view();
    }

    let open = context.open;
    let on_open = {
        let context = context.clone();
        move || {
            context.settings_open.set(false);
            context.open.set(true);
        }
    };

    view! {
        <div
            class="fixed top-4 left-4 max-sm:top-2 max-sm:left-2 z-50 pointer-events-none"
            class:hidden=move || open.get()
        >
            <div class=format!("{} flex items-center pointer-events-auto", styles::PANEL)>
                <IconButton
                    on_click=on_open
                    title="Back to Main Menu (Ctrl+H)"
                    class=styles::BTN_COLLAPSE
                >
                    {icon::arrow_left()}
                </IconButton>
            </div>
        </div>
    }
    .into_view()
}

// ── Main Menu Screen ───────────────────────────────────────────────────────

#[component]
pub fn MainMenu(context: MainMenuContext) -> impl IntoView {
    if !tauri_bridge::is_tauri() {
        return view! {}.into_view();
    }

    let open = context.open;
    let settings_open = context.settings_open;
    let entries = context.entries;
    let loading = context.loading;
    let search_query = context.search_query;
    let pinned_only = context.pinned_only;
    let thumbnails = context.thumbnails;
    let failed_thumbs = context.failed_thumbs;
    let selected_path = context.selected_path;
    let doc = context.doc.clone();
    let rename_input_ref: NodeRef<leptos::html::Input> = create_node_ref();
    let search_input_ref: NodeRef<leptos::html::Input> = create_node_ref();

    let ctx_effect = context.clone();
    let settings_signal = context.settings;
    create_effect(move |_| {
        let is_open = open.get();
        let _theme = settings_signal.get().theme;
        if is_open {
            ctx_effect.refresh();
        }
    });

    {
        let renaming_path = context.renaming_path;
        create_effect(move |_| {
            if renaming_path.get().is_some() {
                focus_and_select_input(rename_input_ref);
            }
        });
    }

    {
        let focus_search_gen = context.focus_search_gen;
        create_effect(move |_| {
            if focus_search_gen.get() > 0 {
                focus_and_select_input(search_input_ref);
            }
        });
    }

    let startup_opts = &[(true, "Menu"), (false, "Blank")];
    let startup_signal = create_rw_signal(context.settings.get_untracked().open_home_on_start);
    {
        let settings = context.settings;
        create_effect(move |_| {
            let val = settings.get().open_home_on_start;
            if startup_signal.get_untracked() != val {
                startup_signal.set(val);
            }
        });
        create_effect(move |_| {
            let val = startup_signal.get();
            if settings.with_untracked(|s| s.open_home_on_start) != val {
                settings.update(|s| s.open_home_on_start = val);
            }
        });
    }

    let filtered_cards = Signal::derive(move || {
        let q = search_query.get();
        let only_pinned = pinned_only.get();
        entries.with(|list| filter_cards(list, &q, only_pinned))
    });

    let ctx_stored = store_value(context.clone());

    (move || {
        if !open.get() {
            return view! {}.into_view();
        }

        let doc = doc.clone();

        view! {
            <div
                class="fixed inset-0 z-[55] bg-bg/95 backdrop-blur-md flex flex-col select-none animate-backdrop-in"
                role="dialog"
                aria-modal="true"
                aria-label="Main Menu"
            >
                // Full-width top bar: Logo top-left, Search center, Actions top-right
                <header class="relative z-20 w-full px-6 pt-5 pb-3 grid grid-cols-[auto_1fr] sm:grid-cols-[1fr_auto_1fr] items-center gap-4 shrink-0">
                    <div class="flex items-center gap-2 min-w-0 justify-self-start">
                        <svg
                            viewBox="0 0 24 24"
                            class="w-4 h-4 text-accent shrink-0"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="2"
                            stroke-linecap="round"
                            stroke-linejoin="round"
                            aria-hidden="true"
                        >
                            <path d="M12 19l7-7 3 3-7 7-3-3z" />
                            <path d="M18 13l-1.5-7.5L2 2l3.5 14.5L13 18l5-5z" />
                            <path d="M2 2l7.586 7.586" />
                            <circle cx="11" cy="11" r="2" />
                        </svg>
                        <span class="text-sm font-semibold tracking-[0.14em] uppercase text-fg">"Inskea"</span>
                    </div>

                    <div class="relative flex items-center col-span-2 order-last sm:order-none sm:col-span-1 sm:justify-self-center w-full sm:w-72 md:w-80">
                        <span class="pointer-events-none absolute left-2.5 text-subtle">
                            {icon::search_small()}
                        </span>
                        <input
                            node_ref=search_input_ref
                            type="text"
                            placeholder="Filter canvases… (/)"
                            class="h-8 w-full pl-8 pr-7 rounded-md border border-border bg-surface/50 text-xs text-fg placeholder:text-subtle focus:outline-none focus:border-accent/60 transition-colors"
                            prop:value=move || search_query.get()
                            on:input=move |ev| search_query.set(event_target_value(&ev))
                            on:keydown=move |ev: web_sys::KeyboardEvent| {
                                if ev.key() == "Escape" {
                                    ev.stop_propagation();
                                    if !search_query.get_untracked().is_empty() {
                                        search_query.set(String::new());
                                    } else if let Some(el) = ev
                                        .target()
                                        .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok())
                                    {
                                        let _ = el.blur();
                                    }
                                } else if ev.key() == "Enter" {
                                    ev.stop_propagation();
                                    ctx_stored.with_value(|c| c.open_selected());
                                }
                            }
                        />
                        <Show when=move || !search_query.get().is_empty()>
                            <button
                                type="button"
                                class="absolute right-1.5 flex items-center justify-center w-5 h-5 rounded text-subtle hover:text-fg transition-colors"
                                title="Clear filter"
                                on:click=move |_| search_query.set(String::new())
                            >
                                <span class="scale-75 flex">{icon::close()}</span>
                            </button>
                        </Show>
                    </div>

                    <div class="flex items-center gap-2 relative justify-self-end">
                        <button
                            type="button"
                            class=styles::BTN_TEXT_ACTIVE
                            on:click=move |_| ctx_stored.with_value(|c| c.create_new_canvas())
                            title="New Canvas (Ctrl+N)"
                        >
                            <span class="flex items-center gap-1.5">
                                {icon::plus_small()}
                                <span>"New"</span>
                            </span>
                        </button>
                        <button
                            type="button"
                            class=styles::BTN_TEXT
                            on:click=move |_| ctx_stored.with_value(|c| c.open_file_dialog())
                            title="Open File… (Ctrl+O)"
                        >
                            "Open…"
                        </button>

                        // Extended settings hidden behind gear button
                        <div class="relative">
                            <button
                                type="button"
                                class=move || {
                                    if settings_open.get() {
                                        "flex items-center justify-center h-8 w-8 rounded-md border border-accent text-accent bg-accent/10 transition-colors"
                                    } else {
                                        "flex items-center justify-center h-8 w-8 rounded-md border border-border text-subtle hover:text-fg hover:bg-surface/50 transition-colors"
                                    }
                                }
                                on:click=move |_| settings_open.update(|v| *v = !*v)
                                title="Directory & App Settings"
                            >
                                {icon::gear()}
                            </button>

                            <Show when=move || settings_open.get()>
                                <div
                                    class="fixed inset-0 z-10"
                                    on:click=move |_| settings_open.set(false)
                                ></div>
                                <div class="absolute right-0 top-full mt-2 z-20 w-72 rounded-lg bg-panel/95 backdrop-blur-md border border-border shadow-xl p-4 space-y-3 animate-dropdown-in">
                                    <div class="space-y-1.5">
                                        <div class="flex items-center justify-between">
                                            <span class=styles::SETTINGS_LABEL>"Save directory"</span>
                                            {move || {
                                                ctx_stored.with_value(|c| c.save_dir.get().is_some()).then(|| view! {
                                                    <button
                                                        type="button"
                                                        class="text-[11px] text-subtle hover:text-accent transition-colors"
                                                        on:click=move |_| ctx_stored.with_value(|c| c.reset_save_dir())
                                                    >
                                                        "Reset"
                                                    </button>
                                                })
                                            }}
                                        </div>
                                        <div
                                            class="rounded-md border border-border bg-bg/70 px-2.5 py-1.5 font-mono text-[11px] text-fg truncate"
                                            title=move || ctx_stored.with_value(|c| c.effective_dir.get())
                                        >
                                            {move || {
                                                let d = ctx_stored.with_value(|c| c.effective_dir.get());
                                                if d.is_empty() { "Default".to_string() } else { d }
                                            }}
                                        </div>
                                        <div class="flex gap-1.5">
                                            <button
                                                type="button"
                                                class="flex-1 h-7 rounded-md border border-border text-xs text-fg hover:bg-surface/60 transition-colors"
                                                on:click=move |_| ctx_stored.with_value(|c| c.change_save_dir())
                                            >
                                                "Change…"
                                            </button>
                                            <button
                                                type="button"
                                                class="flex-1 h-7 rounded-md border border-border text-xs text-fg hover:bg-surface/60 transition-colors"
                                                on:click=move |_| {
                                                    let dir = ctx_stored.with_value(|c| c.save_dir.get_untracked());
                                                    spawn_local(async move {
                                                        let _ = tauri_bridge::open_directory(dir.as_deref()).await;
                                                    });
                                                }
                                            >
                                                "Open Folder"
                                            </button>
                                        </div>
                                    </div>

                                    <div class="h-px bg-border/70"></div>

                                    <div class="flex items-center justify-between">
                                        <span class=styles::SETTINGS_LABEL>"On launch"</span>
                                        <SegmentedControl options=startup_opts active=startup_signal />
                                    </div>

                                    <div class="h-px bg-border/70"></div>

                                    <div class="flex gap-1.5">
                                        <button
                                            type="button"
                                            class="flex-1 h-7 rounded-md border border-border text-[11px] text-subtle hover:text-fg hover:bg-surface/60 transition-colors"
                                            on:click=move |_| {
                                                settings_open.set(false);
                                                ctx_stored.with_value(|c| c.theme_open.set(true));
                                            }
                                        >
                                            "Theme"
                                        </button>
                                        <button
                                            type="button"
                                            class="flex-1 h-7 rounded-md border border-border text-[11px] text-subtle hover:text-fg hover:bg-surface/60 transition-colors"
                                            on:click=move |_| {
                                                settings_open.set(false);
                                                ctx_stored.with_value(|c| c.shortcuts_open.set(true));
                                            }
                                        >
                                            "Shortcuts"
                                        </button>
                                        <button
                                            type="button"
                                            class="flex-1 h-7 rounded-md border border-border text-[11px] text-subtle hover:text-fg hover:bg-surface/60 transition-colors"
                                            on:click=move |_| {
                                                settings_open.set(false);
                                                ctx_stored.with_value(|c| c.whats_new_open.set(true));
                                            }
                                        >
                                            "What's New"
                                        </button>
                                    </div>
                                </div>
                            </Show>
                        </div>

                        <button
                            type="button"
                            class="flex items-center justify-center h-8 w-8 rounded-md text-subtle hover:text-fg hover:bg-surface/50 transition-colors"
                            on:click=move |_| ctx_stored.with_value(|c| c.close_menu())
                            title="Back to Canvas (Esc)"
                        >
                            {icon::close()}
                        </button>
                    </div>
                </header>

                <div class="flex-1 overflow-y-auto">
                    <div class="max-w-4xl w-full mx-auto px-6 pt-4 pb-12 flex flex-col gap-4">
                        // Filter bar below header: Pins filter on left, count on right
                        <div class="flex items-center justify-between gap-3 border-b border-border/50 pb-3">
                            <div class="flex items-center gap-1.5">
                                <button
                                    type="button"
                                    class=move || {
                                        if !pinned_only.get() {
                                            "h-7 px-2.5 rounded-md border border-accent/50 text-accent bg-accent/10 text-xs transition-colors"
                                        } else {
                                            "h-7 px-2.5 rounded-md border border-transparent text-subtle hover:text-fg hover:bg-surface/50 text-xs transition-colors"
                                        }
                                    }
                                    on:click=move |_| pinned_only.set(false)
                                >
                                    "All"
                                </button>
                                <button
                                    type="button"
                                    class=move || {
                                        if pinned_only.get() {
                                            "h-7 px-2.5 rounded-md border border-accent/50 text-accent bg-accent/10 text-xs flex items-center gap-1.5 transition-colors"
                                        } else {
                                            "h-7 px-2.5 rounded-md border border-transparent text-subtle hover:text-fg hover:bg-surface/50 text-xs flex items-center gap-1.5 transition-colors"
                                        }
                                    }
                                    on:click=move |_| pinned_only.update(|v| *v = !*v)
                                    title="Show pinned only"
                                >
                                    {move || icon::pin_small(pinned_only.get())}
                                    <span>"Pinned"</span>
                                </button>
                            </div>

                            <span class="text-[11px] text-subtle tabular-nums">
                                {move || {
                                    let shown = filtered_cards.get().len();
                                    let total = entries.with(|l| l.len());
                                    if total == 0 {
                                        String::new()
                                    } else if shown == total {
                                        format!("{total} {}", if total == 1 { "canvas" } else { "canvases" })
                                    } else {
                                        format!("{shown} of {total}")
                                    }
                                }}
                            </span>
                        </div>

                        // Card Grid
                        <main class="w-full">
                    {move || {
                        let cards = filtered_cards.get();
                        if loading.get() && cards.is_empty() {
                            return view! {
                                <div class="py-24 text-center text-xs text-subtle">"Loading canvases…"</div>
                            }.into_view();
                        }
                        if cards.is_empty() {
                            let has_any = entries.with(|list| !list.is_empty());
                            if has_any {
                                return view! {
                                    <div class="py-24 text-center space-y-3">
                                        <p class="text-sm text-fg">"No matching canvases"</p>
                                        <button
                                            type="button"
                                            class=styles::BTN_TEXT
                                            on:click=move |_| {
                                                search_query.set(String::new());
                                                pinned_only.set(false);
                                            }
                                        >
                                            "Clear filters"
                                        </button>
                                    </div>
                                }.into_view();
                            }
                            return view! {
                                <div class="py-24 text-center space-y-2">
                                    <p class="text-sm text-fg">"No canvases found"</p>
                                    <p class="text-xs text-subtle">
                                        "Create a new board with Ctrl+N or change the save folder in settings."
                                    </p>
                                </div>
                            }.into_view();
                        }

                        let now_ms = current_epoch_ms();
                        let active_path = doc.saved_path.get();

                        view! {
                            <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
                                {cards.into_iter().map(|(global_idx, card)| {
                                    let path = card.path.clone();
                                    let path_click_guard = card.path.clone();
                                    let path_thumb = card.path.clone();
                                    let path_failed = card.path.clone();
                                    let path_pin = card.path.clone();
                                    let path_ctx = card.path.clone();
                                    let path_more = card.path.clone();
                                    let path_renaming = card.path.clone();
                                    let name = card.name.clone();
                                    let name_ctx = card.name.clone();
                                    let name_more = card.name.clone();
                                    let name_rename = card.name.clone();
                                    let path_sel = card.path.clone();
                                    let is_open = active_path.as_deref() == Some(card.path.as_str());
                                    let pinned = card.pinned;
                                    let has_custom = card.custom_preview_path.is_some();
                                    let quick_badge = (global_idx < 3).then(|| format!("Ctrl+{}", global_idx + 1));

                                    let ts = card.last_opened_ms.unwrap_or(0).max(card.modified_ms);
                                    let meta_line = format!(
                                        "{} {} · {} · {}",
                                        card.element_count,
                                        if card.element_count == 1 { "item" } else { "items" },
                                        format_file_size(card.size_bytes),
                                        format_relative_time(ts, now_ms),
                                    );

                                    let card_border = move || {
                                        let is_selected =
                                            selected_path.get().as_deref() == Some(path_sel.as_str());
                                        if is_selected {
                                            "group relative rounded-lg border border-accent ring-2 ring-accent/40 bg-panel/80 overflow-hidden transition-colors cursor-pointer"
                                        } else if is_open {
                                            "group relative rounded-lg border border-accent/60 bg-panel/60 hover:bg-panel/90 overflow-hidden transition-colors cursor-pointer"
                                        } else {
                                            "group relative rounded-lg border border-border/80 bg-panel/45 hover:border-subtle hover:bg-panel/80 overflow-hidden transition-colors cursor-pointer"
                                        }
                                    };

                                    view! {
                                        <div
                                            class=card_border
                                            on:click=move |_| {
                                                let renaming_this = ctx_stored.with_value(|c| {
                                                    c.renaming_path.get_untracked().as_deref() == Some(path_click_guard.as_str())
                                                });
                                                if !renaming_this {
                                                    ctx_stored.with_value(|c| c.open_canvas(path.clone()));
                                                }
                                            }
                                            on:contextmenu=move |ev: web_sys::MouseEvent| {
                                                ev.prevent_default();
                                                ev.stop_propagation();
                                                ctx_stored.with_value(|c| c.menu.set(Some(CardContextMenu {
                                                    path: path_ctx.clone(),
                                                    name: name_ctx.clone(),
                                                    pinned,
                                                    has_custom_preview: has_custom,
                                                    x: ev.client_x() as f64,
                                                    y: ev.client_y() as f64,
                                                })));
                                            }
                                        >
                                            <div class="relative aspect-[16/10] bg-surface/50 border-b border-border/60 overflow-hidden flex items-center justify-center">
                                                {move || {
                                                    if let Some(url) = thumbnails.get().get(&path_thumb).cloned() {
                                                        view! {
                                                            <img
                                                                src=url
                                                                alt=""
                                                                class="w-full h-full object-contain"
                                                                draggable="false"
                                                            />
                                                        }.into_view()
                                                    } else if card.element_count == 0
                                                        || failed_thumbs.get().contains(&path_failed)
                                                    {
                                                        view! {
                                                            <div class="w-16 h-10 rounded border border-dashed border-border/80"></div>
                                                        }.into_view()
                                                    } else {
                                                        view! {
                                                            <span class="text-[11px] text-subtle">"Rendering…"</span>
                                                        }.into_view()
                                                    }
                                                }}

                                                {quick_badge.map(|b| view! {
                                                    <span class="absolute top-2 left-2 px-1.5 py-0.5 rounded bg-bg/75 backdrop-blur-sm border border-border/70 font-mono text-[10px] text-subtle">
                                                        {b}
                                                    </span>
                                                })}

                                                <div class="absolute top-2 right-2 flex items-center gap-1">
                                                    <button
                                                        type="button"
                                                        class=if pinned {
                                                            "p-1.5 rounded-md bg-bg/80 backdrop-blur-sm text-accent border border-accent/40 transition-opacity"
                                                        } else {
                                                            "p-1.5 rounded-md bg-bg/80 backdrop-blur-sm text-subtle hover:text-fg border border-border/70 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 transition-opacity"
                                                        }
                                                        title=if pinned { "Unpin" } else { "Pin" }
                                                        on:click=move |ev: web_sys::MouseEvent| {
                                                            ev.stop_propagation();
                                                            ctx_stored.with_value(|c| c.toggle_pin(path_pin.clone(), pinned));
                                                        }
                                                    >
                                                        {icon::pin_small(pinned)}
                                                    </button>
                                                    <button
                                                        type="button"
                                                        class="p-1.5 rounded-md bg-bg/80 backdrop-blur-sm text-subtle hover:text-fg border border-border/70 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 transition-opacity"
                                                        title="More actions"
                                                        aria-label="More actions"
                                                        on:click=move |ev: web_sys::MouseEvent| {
                                                            ev.stop_propagation();
                                                            let (x, y) = ev
                                                                .current_target()
                                                                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                                                                .map(|el| {
                                                                    let r = el.get_bounding_client_rect();
                                                                    (r.left(), r.bottom() + 4.0)
                                                                })
                                                                .unwrap_or((ev.client_x() as f64, ev.client_y() as f64));
                                                            ctx_stored.with_value(|c| c.menu.set(Some(CardContextMenu {
                                                                path: path_more.clone(),
                                                                name: name_more.clone(),
                                                                pinned,
                                                                has_custom_preview: has_custom,
                                                                x,
                                                                y,
                                                            })));
                                                        }
                                                    >
                                                        {icon::more_small()}
                                                    </button>
                                                </div>
                                            </div>

                                            <div class="px-3.5 py-2.5">
                                                <div class="flex items-center justify-between gap-2">
                                                    {move || {
                                                        if ctx_stored.with_value(|c| c.renaming_path.get().as_deref() == Some(path_renaming.as_str())) {
                                                            view! {
                                                                <input
                                                                    node_ref=rename_input_ref
                                                                    type="text"
                                                                    class="w-full h-6 px-1.5 rounded border border-accent bg-bg text-xs text-fg focus:outline-none"
                                                                    prop:value=move || ctx_stored.with_value(|c| c.rename_draft.get())
                                                                    on:click=move |ev| ev.stop_propagation()
                                                                    on:input=move |ev| ctx_stored.with_value(|c| c.rename_draft.set(event_target_value(&ev)))
                                                                    on:blur=move |_| ctx_stored.with_value(|c| c.commit_rename())
                                                                    on:keydown=move |ev: web_sys::KeyboardEvent| {
                                                                        ev.stop_propagation();
                                                                        if ev.key() == "Enter" {
                                                                            ctx_stored.with_value(|c| c.commit_rename());
                                                                        } else if ev.key() == "Escape" {
                                                                            ctx_stored.with_value(|c| c.renaming_path.set(None));
                                                                        }
                                                                    }
                                                                />
                                                            }.into_view()
                                                        } else {
                                                            let p_dbl = path_renaming.clone();
                                                            let n_dbl = name_rename.clone();
                                                            view! {
                                                                <span
                                                                    class="text-xs font-medium text-fg truncate"
                                                                    on:dblclick=move |ev: web_sys::MouseEvent| {
                                                                        ev.stop_propagation();
                                                                        ctx_stored.with_value(|c| c.begin_rename(p_dbl.clone(), n_dbl.clone()));
                                                                    }
                                                                >
                                                                    {name.clone()}
                                                                </span>
                                                            }.into_view()
                                                        }
                                                    }}
                                                    {is_open.then(|| view! {
                                                        <span class="w-1.5 h-1.5 rounded-full bg-accent shrink-0" title="Currently open"></span>
                                                    })}
                                                </div>
                                                <div class="mt-0.5 text-[11px] text-subtle tabular-nums truncate">
                                                    {meta_line}
                                                </div>
                                            </div>
                                        </div>
                                    }
                                }).collect::<Vec<_>>()}
                            </div>
                        }.into_view()
                    }}
                        </main>
                    </div>
                </div>

                // Card Right-Click Context Menu
                {move || {
                    let Some(m) = ctx_stored.with_value(|c| c.menu.get()) else {
                        return view! {}.into_view();
                    };
                    let menu_sig = ctx_stored.with_value(|c| c.menu);
                    let size = crate::util::window_size();
                    let left = m.x.min(size.x - 196.0).max(8.0);
                    let top = m.y.min(size.y - 220.0).max(8.0);
                    let style = format!("left:{left}px;top:{top}px;");
                    let path_o = m.path.clone();
                    let path_p = m.path.clone();
                    let path_r = m.path.clone();
                    let name_r = m.name.clone();
                    let path_c = m.path.clone();
                    let path_clr = m.path.clone();
                    let path_d = m.path.clone();
                    let name_d = m.name.clone();

                    view! {
                        <>
                            <div
                                class="fixed inset-0 z-[58]"
                                on:click=move |_| menu_sig.set(None)
                                on:contextmenu=move |ev| {
                                    ev.prevent_default();
                                    menu_sig.set(None);
                                }
                            ></div>
                            <div
                                class="fixed z-[59] min-w-44 rounded-lg bg-panel/95 backdrop-blur-md border border-border shadow-xl py-1 text-xs"
                                style=style
                                role="menu"
                            >
                                <button
                                    class=styles::MENU_ITEM
                                    role="menuitem"
                                    on:click=move |_| ctx_stored.with_value(|c| c.open_canvas(path_o.clone()))
                                >
                                    <span>"Open"</span>
                                </button>
                                <button
                                    class=styles::MENU_ITEM
                                    role="menuitem"
                                    on:click=move |_| {
                                        menu_sig.set(None);
                                        ctx_stored.with_value(|c| c.toggle_pin(path_p.clone(), m.pinned));
                                    }
                                >
                                    <span>{if m.pinned { "Unpin" } else { "Pin to top" }}</span>
                                </button>
                                <button
                                    class=styles::MENU_ITEM
                                    role="menuitem"
                                    on:click=move |_| ctx_stored.with_value(|c| c.begin_rename(path_r.clone(), name_r.clone()))
                                >
                                    <span>"Rename"</span>
                                </button>
                                <button
                                    class=styles::MENU_ITEM
                                    role="menuitem"
                                    on:click=move |_| {
                                        menu_sig.set(None);
                                        ctx_stored.with_value(|c| c.choose_custom_preview(path_c.clone()));
                                    }
                                >
                                    <span class="flex items-center gap-2">
                                        {icon::image_small()}
                                        <span>"Set Cover Image…"</span>
                                    </span>
                                </button>
                                {m.has_custom_preview.then(|| view! {
                                    <button
                                        class=styles::MENU_ITEM
                                        role="menuitem"
                                        on:click=move |_| {
                                            menu_sig.set(None);
                                            ctx_stored.with_value(|c| c.clear_custom_preview(path_clr.clone()));
                                        }
                                    >
                                        <span>"Reset Cover to Board"</span>
                                    </button>
                                })}
                                <div class="h-px bg-border/60 my-1"></div>
                                <button
                                    class="flex items-center justify-between w-full text-left px-4 py-1.5 text-xs text-red hover:bg-red/10 transition-colors"
                                    role="menuitem"
                                    on:click=move |_| {
                                        ctx_stored.with_value(|c| c.request_delete(path_d.clone(), name_d.clone()));
                                    }
                                >
                                    <span>"Delete"</span>
                                    <span class="text-red">{icon::trash_small()}</span>
                                </button>
                            </div>
                        </>
                    }.into_view()
                }}

                // Delete Confirmation Dialog
                {move || {
                    let Some(pending) = ctx_stored.with_value(|c| c.pending_delete.get()) else {
                        return view! {}.into_view();
                    };
                    let pending_sig = ctx_stored.with_value(|c| c.pending_delete);
                    view! {
                        <>
                            <div
                                class="fixed inset-0 z-[60] bg-black/40"
                                on:click=move |_| pending_sig.set(None)
                            ></div>
                            <div class="fixed inset-0 z-[61] grid place-items-center pointer-events-none">
                                <div
                                    class=format!("{} w-80 p-5", styles::PANEL)
                                    role="dialog"
                                    aria-modal="true"
                                    aria-label="Delete canvas"
                                >
                                    <h2 class="text-sm font-medium text-fg">"Delete canvas"</h2>
                                    <p class="mt-2 text-xs text-subtle">
                                        "Delete \"" {pending.name} "\"? This removes the file from disk."
                                    </p>
                                    <div class="mt-5 flex justify-end gap-2">
                                        <button
                                            type="button"
                                            class=styles::BTN_TEXT
                                            autofocus=true
                                            on:click=move |_| pending_sig.set(None)
                                        >
                                            "Cancel"
                                        </button>
                                        <button
                                            type="button"
                                            class="flex items-center justify-center h-8 px-3 text-xs font-medium rounded-md border border-red bg-red text-bg hover:bg-red/90 transition-colors"
                                            on:click=move |_| ctx_stored.with_value(|c| c.confirm_delete())
                                        >
                                            "Delete"
                                        </button>
                                    </div>
                                </div>
                            </div>
                        </>
                    }.into_view()
                }}
            </div>
        }.into_view()
    }).into_view()
}

/// Persistent 5-second undo bar shown at the bottom after deleting a canvas.
#[component]
pub fn DeleteUndoBanner(context: MainMenuContext) -> impl IntoView {
    if !tauri_bridge::is_tauri() {
        return view! {}.into_view();
    }

    let delete_undo = context.delete_undo;
    let ctx_stored = store_value(context);
    let each_undo = move || delete_undo.get().into_iter().collect::<Vec<_>>();

    view! {
        <div class="fixed bottom-4 left-1/2 -translate-x-1/2 z-[72] flex flex-col items-center pointer-events-none">
            <For each=each_undo key=|u| u.id let:undo>
                <div class="pointer-events-auto relative overflow-hidden rounded-lg border border-border bg-panel/95 backdrop-blur-md shadow-xl px-3.5 py-2 flex items-center gap-3 text-xs text-fg animate-section-in">
                    <span class="truncate max-w-56">
                        "Deleted \"" {undo.name} "\""
                    </span>
                    <button
                        type="button"
                        class="px-2.5 py-1 rounded border border-border bg-surface/60 text-fg font-medium hover:bg-surface hover:border-subtle transition-colors shrink-0"
                        on:click=move |_| ctx_stored.with_value(|c| c.undo_delete())
                    >
                        "Undo"
                    </button>
                    <div class="pointer-events-none absolute inset-x-0 bottom-0 h-[2px] bg-white animate-undo-shrink"></div>
                </div>
            </For>
        </div>
    }
    .into_view()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_file_sizes_concisely() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(14_336), "14 KB");
        assert_eq!(format_file_size(1_572_864), "1.5 MB");
    }

    #[test]
    fn formats_relative_timestamps() {
        let now = 1_700_000_000_000;
        assert_eq!(format_relative_time(now - 20_000, now), "Just now");
        assert_eq!(format_relative_time(now - 12 * 60_000, now), "12m ago");
        assert_eq!(format_relative_time(now - 3 * 3_600_000, now), "3h ago");
        assert_eq!(format_relative_time(now - 2 * 86_400_000, now), "2d ago");
    }

    #[test]
    fn sorts_pinned_then_recent_and_maps_quick_open_slots() {
        let mut meta = CanvasMetadataStore::default();
        meta.pinned.push("/dir/older-pinned.skea".into());
        meta.last_opened_ms
            .insert("/dir/opened-latest.skea".into(), 5000);

        let entries = vec![
            CanvasFileEntry {
                path: "/dir/older-pinned.skea".into(),
                name: "older-pinned".into(),
                size_bytes: 100,
                modified_ms: 1000,
                content: String::new(),
            },
            CanvasFileEntry {
                path: "/dir/modified-mid.skea".into(),
                name: "modified-mid".into(),
                size_bytes: 200,
                modified_ms: 3000,
                content: String::new(),
            },
            CanvasFileEntry {
                path: "/dir/opened-latest.skea".into(),
                name: "opened-latest".into(),
                size_bytes: 300,
                modified_ms: 2000,
                content: String::new(),
            },
        ];

        let cards = build_sorted_cards(entries, &meta);
        assert_eq!(quick_open_target(&cards, 0), Some("/dir/older-pinned.skea"));
        assert_eq!(
            quick_open_target(&cards, 1),
            Some("/dir/opened-latest.skea")
        );
        assert_eq!(quick_open_target(&cards, 2), Some("/dir/modified-mid.skea"));
        assert_eq!(quick_open_target(&cards, 3), None);
    }

    #[test]
    fn steps_grid_selection_with_bounds() {
        let paths: Vec<String> = (0..5).map(|i| format!("/dir/c{i}.skea")).collect();
        assert_eq!(
            step_grid_selection(&paths, None, 1, 0, 3).as_deref(),
            Some("/dir/c0.skea")
        );
        assert_eq!(
            step_grid_selection(&paths, Some("/dir/c0.skea"), 0, 1, 3).as_deref(),
            Some("/dir/c3.skea")
        );
        assert_eq!(
            step_grid_selection(&paths, Some("/dir/c3.skea"), 1, 0, 3).as_deref(),
            Some("/dir/c4.skea")
        );
        assert_eq!(
            step_grid_selection(&paths, Some("/dir/c3.skea"), 0, -1, 3).as_deref(),
            Some("/dir/c0.skea")
        );
    }
}
