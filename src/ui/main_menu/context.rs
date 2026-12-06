//! Reactive state and async Tauri operations for the desktop Main Menu.

use super::data::{
    build_sorted_cards, filter_cards, quick_open_target, sort_cards, step_grid_selection,
    CanvasCardData, CardContextMenu, DeletedCanvasUndo, PendingDelete,
};
use crate::canvas::settings::{CanvasSettings, Theme};
use crate::document::{DocContext, PendingAction, RequestAction};
use crate::skea;
use crate::tauri_bridge;
use crate::ui::settings::{resolve_default_dir, set_active_save_dir};
use crate::ui::{export, file_ops, notify};
use leptos::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use wasm_bindgen_futures::spawn_local;

static NEXT_UNDO_ID: AtomicU64 = AtomicU64::new(1);

const THUMB_MAX_W: u32 = 480;
const THUMB_MAX_H: u32 = 300;
const THUMB_CACHE_MAX_ENTRIES: usize = 64;
const THUMB_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;
const COVER_CACHE_MAX_ENTRIES: usize = 32;
const COVER_CACHE_MAX_BYTES: usize = 24 * 1024 * 1024;

type ThumbCache = crate::util::BoundedCache<(String, u64, &'static str), Rc<str>>;
type CoverCache = crate::util::BoundedCache<(String, String), Rc<str>>;

thread_local! {
    /// Bounded cache of reduced-resolution PNG data URLs keyed by `(path, modified_ms, theme_attr)`.
    static THUMB_CACHE: std::cell::RefCell<ThumbCache> =
        std::cell::RefCell::new(ThumbCache::new(THUMB_CACHE_MAX_ENTRIES, THUMB_CACHE_MAX_BYTES));
    /// Bounded cache of custom cover image data URLs keyed by `(canvas_path, image_path)`.
    static COVER_CACHE: std::cell::RefCell<CoverCache> =
        std::cell::RefCell::new(CoverCache::new(COVER_CACHE_MAX_ENTRIES, COVER_CACHE_MAX_BYTES));
}

fn evict_cover_cache(canvas_path: &str) {
    COVER_CACHE.with(|c| {
        c.borrow_mut().retain(|(p, _), _| p != canvas_path);
    });
}

fn evict_thumb_cache(canvas_path: &str) {
    THUMB_CACHE.with(|c| {
        c.borrow_mut().retain(|(p, _, _), _| p != canvas_path);
    });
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
    pub thumbnails: RwSignal<HashMap<String, Rc<str>>>,
    pub failed_thumbs: RwSignal<HashSet<String>>,
    refresh_gen: RwSignal<u64>,
    pub(super) menu: RwSignal<Option<CardContextMenu>>,
    pub pending_delete: RwSignal<Option<PendingDelete>>,
    pub delete_undo: RwSignal<Option<DeletedCanvasUndo>>,
    pub selected_path: RwSignal<Option<String>>,
    pub focus_search_gen: RwSignal<u64>,
    pub(super) renaming_path: RwSignal<Option<String>>,
    pub(super) rename_draft: RwSignal<String>,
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
        let paths: Vec<String> = self
            .visible_cards_untracked()
            .into_iter()
            .map(|c| c.path)
            .collect();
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
        let Some(sel) = self.selected_path.get_untracked() else {
            return;
        };
        if let Some(card) = self
            .visible_cards_untracked()
            .into_iter()
            .find(|c| c.path == sel)
        {
            self.begin_rename(card.path, card.name);
        }
    }

    pub fn delete_selected(&self) {
        let Some(sel) = self.selected_path.get_untracked() else {
            return;
        };
        if let Some(card) = self
            .visible_cards_untracked()
            .into_iter()
            .find(|c| c.path == sel)
        {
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
                    let cards = build_sorted_cards(raw_entries, &meta);
                    let theme = ctx.settings.with_untracked(|s| s.theme);
                    if ctx.selected_path.with_untracked(|sel| {
                        sel.as_ref()
                            .is_some_and(|p| !cards.iter().any(|c| &c.path == p))
                    }) {
                        ctx.selected_path.set(None);
                    }
                    ctx.entries.set(cards.clone());
                    ctx.loading.set(false);
                    ctx.populate_thumbnails(cards, theme, gen);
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

    fn populate_thumbnails(&self, cards: Vec<CanvasCardData>, theme: Theme, gen: u64) {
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
                        let shared: Rc<str> = Rc::from(data_url);
                        let bytes = shared.len();
                        COVER_CACHE.with(|c| {
                            c.borrow_mut().insert(cover_key, Rc::clone(&shared), bytes);
                        });
                        initial.insert(card.path.clone(), shared);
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
                let Ok(raw_content) = tauri_bridge::load_skea(&card.path).await else {
                    failed_thumbs.update(|set| {
                        set.insert(card.path.clone());
                    });
                    continue;
                };
                if !is_current() {
                    return;
                }
                let Ok(scene) = skea::load_from_str(&raw_content) else {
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
                    let shared: Rc<str> = Rc::from(data_url);
                    let bytes = shared.len();
                    let cache_key = (card.path.clone(), card.modified_ms, theme.attr());
                    THUMB_CACHE.with(|c| {
                        c.borrow_mut().insert(cache_key, Rc::clone(&shared), bytes);
                    });
                    thumbnails.update(|map| {
                        map.insert(card.path.clone(), shared);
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
        if !tauri_bridge::is_tauri() {
            let doc = self.doc.clone();
            (self.request_action)(PendingAction {
                label: "open another drawing",
                run: Rc::new(move || file_ops::file_open(doc.clone())),
            });
            return;
        }
        let ctx = self.clone();
        spawn_local(async move {
            let dir = resolve_default_dir().await;
            if let Some(path) = tauri_bridge::pick_open_path(dir.as_deref()).await {
                ctx.open_canvas(path);
            }
        });
    }

    /// Quick-open slot `0`, `1`, or `2` (`Ctrl+1`, `Ctrl+2`, `Ctrl+3`).
    pub fn open_quick_slot(&self, slot: usize) {
        if !tauri_bridge::is_tauri() {
            return;
        }
        if self.open.get_untracked() {
            let cached = self.entries.with_untracked(|list| {
                (!list.is_empty()).then(|| quick_open_target(list, slot).map(str::to_string))
            });
            if let Some(target) = cached {
                match target {
                    Some(path) => self.open_canvas(path),
                    None => notify::info(
                        self.doc.notifications,
                        format!("No canvas in quick-open slot {}", slot + 1),
                    ),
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
                    evict_cover_cache(&canvas_path);
                    if let Ok(data_url) = tauri_bridge::read_image_data(&img_path).await {
                        let shared: Rc<str> = Rc::from(data_url);
                        let bytes = shared.len();
                        COVER_CACHE.with(|c| {
                            c.borrow_mut().insert(
                                (canvas_path.clone(), img_path.clone()),
                                Rc::clone(&shared),
                                bytes,
                            );
                        });
                        ctx.thumbnails.update(|map| {
                            map.insert(canvas_path.clone(), shared);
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
            evict_cover_cache(&canvas_path);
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
            evict_cover_cache(&pending.path);
            evict_thumb_cache(&pending.path);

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
                    evict_cover_cache(&old_path);
                    evict_thumb_cache(&old_path);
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
