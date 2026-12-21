use crate::canvas::settings::CanvasSettings;
use crate::document::{DocContext, PendingAction, RequestAction};
use crate::skea;
use crate::tauri_bridge;
use crate::ui::settings::{set_active_save_dir, settings_from_toml, settings_to_toml};
use crate::ui::{file_ops, notify, PanelZone};
use leptos::leptos_dom::helpers::TimeoutHandle;
use leptos::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use wasm_bindgen_futures::spawn_local;

/// Update the window title on both targets: `document.title` for the browser,
/// and the native window through Tauri (which does not track document.title).
fn update_window_title(title: &str) {
    if let Some(document) = web_sys::window().and_then(|window| window.document()) {
        document.set_title(title);
    }
    if tauri_bridge::is_tauri() {
        tauri_bridge::set_window_title(title);
    }
}

/// Apply parsed settings TOML to reactive state and panel zones.
fn apply_loaded_settings(
    content: &str,
    settings: RwSignal<CanvasSettings>,
    save_dir: RwSignal<Option<String>>,
    tools_zone: RwSignal<PanelZone>,
    shapes_zone: RwSignal<PanelZone>,
    toolbar_zone: RwSignal<PanelZone>,
) {
    if let Some((loaded_settings, loaded_dir)) = settings_from_toml(content) {
        settings.set(loaded_settings);
        save_dir.set(loaded_dir.clone());
        set_active_save_dir(loaded_dir);
        tools_zone.set(loaded_settings.tools_zone);
        shapes_zone.set(loaded_settings.shapes_zone);
        toolbar_zone.set(loaded_settings.toolbar_zone);
    }
}

/// Wire Tauri close-requested / single-instance open-file listeners, or browser `beforeunload`.
pub fn register_close_and_open_guards(
    is_tauri: bool,
    doc: DocContext,
    request_action: RequestAction,
    on_text_commit: RwSignal<Option<Rc<dyn Fn()>>>,
    main_menu_open: RwSignal<bool>,
) {
    if is_tauri {
        let request = request_action.clone();
        tauri_bridge::on_close_requested(move || {
            if let Some(commit) = on_text_commit.get_untracked() {
                commit();
            }
            request(PendingAction {
                label: "close Inskea",
                run: Rc::new(tauri_bridge::close_window),
            });
        });

        let open_file: Rc<dyn Fn(String)> = {
            let doc = doc.clone();
            let request = request_action.clone();
            Rc::new(move |path: String| {
                let doc = doc.clone();
                request(PendingAction {
                    label: "open another drawing",
                    run: Rc::new(move || {
                        main_menu_open.set(false);
                        file_ops::open_path(doc.clone(), path.clone());
                    }),
                });
            })
        };
        tauri_bridge::on_open_file(move |path| open_file(path));
    } else {
        let handle = window_event_listener(
            leptos::ev::beforeunload,
            move |event: web_sys::BeforeUnloadEvent| {
                if let Some(commit) = on_text_commit.get_untracked() {
                    commit();
                }
                if doc.is_dirty_now() {
                    event.prevent_default();
                    event.set_return_value("You have unsaved changes.");
                }
            },
        );
        on_cleanup(move || handle.remove());
    }
}

/// Extract the filename segment from a POSIX or Windows path (safe in WASM where
/// `std::path::Path` does not recognize `\` as a separator).
fn file_name_from_path(path: &str) -> Option<&str> {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let name = trimmed.rsplit(['/', '\\']).next()?;
    let bytes = name.as_bytes();
    if name.is_empty() || (bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':') {
        return None;
    }
    Some(name)
}

/// Keep the window title synchronized with the active filename and dirty state,
/// and debounce dirty-flag recomputation after scene edits.
pub fn register_window_title_and_dirty_check(doc: DocContext) {
    let saved_path = doc.saved_path;
    let dirty = doc.dirty;
    let scene = doc.scene;

    create_effect(move |_| {
        let is_dirty = dirty.get();
        let name = saved_path.with(|path| {
            path.as_deref()
                .and_then(file_name_from_path)
                .unwrap_or("Untitled")
                .to_string()
        });
        let title = format!("{name}{} - Inskea", if is_dirty { " *" } else { "" });
        update_window_title(&title);
    });

    let dirty_generation = create_rw_signal(0_u64);
    let dirty_timer: Rc<RefCell<Option<TimeoutHandle>>> = Rc::new(RefCell::new(None));
    {
        let dirty_timer = dirty_timer.clone();
        on_cleanup(move || {
            if let Some(handle) = dirty_timer.borrow_mut().take() {
                handle.clear();
            }
        });
    }
    create_effect(move |_| {
        scene.with(|_| ());
        if let Some(handle) = dirty_timer.borrow_mut().take() {
            handle.clear();
        }
        let generation = dirty_generation.get_untracked().wrapping_add(1);
        dirty_generation.set(generation);
        let doc = doc.clone();
        let timer_slot = dirty_timer.clone();
        if let Ok(handle) = set_timeout_with_handle(
            move || {
                *timer_slot.borrow_mut() = None;
                if dirty_generation.get_untracked() == generation {
                    dirty.set(doc.is_dirty_now());
                }
            },
            Duration::from_millis(250),
        ) {
            *dirty_timer.borrow_mut() = Some(handle);
        }
    });
}

/// Load settings on startup, install desktop fonts / open CLI file or home menu,
/// recover browser autosave, and persist settings + theme changes.
#[allow(clippy::too_many_arguments)]
pub fn register_settings_and_startup(
    is_tauri: bool,
    doc: DocContext,
    request_action: RequestAction,
    settings: RwSignal<CanvasSettings>,
    save_dir: RwSignal<Option<String>>,
    tools_zone: RwSignal<PanelZone>,
    shapes_zone: RwSignal<PanelZone>,
    toolbar_zone: RwSignal<PanelZone>,
    main_menu_open: RwSignal<bool>,
) -> RwSignal<bool> {
    let initialized = create_rw_signal(false);

    if is_tauri {
        crate::fonts::ensure_fonts_installed();
        let doc_start = doc.clone();
        spawn_local(async move {
            if let Ok(content) = tauri_bridge::load_settings().await {
                apply_loaded_settings(
                    &content,
                    settings,
                    save_dir,
                    tools_zone,
                    shapes_zone,
                    toolbar_zone,
                );
            }
            if let Some(path) = tauri_bridge::startup_file().await {
                request_action(PendingAction {
                    label: "open another drawing",
                    run: Rc::new(move || {
                        main_menu_open.set(false);
                        file_ops::open_path(doc_start.clone(), path.clone());
                    }),
                });
            } else if settings.get_untracked().open_home_on_start {
                main_menu_open.set(true);
            }
            initialized.set(true);
        });
    } else {
        if let Some(content) = crate::storage::load_settings() {
            apply_loaded_settings(
                &content,
                settings,
                save_dir,
                tools_zone,
                shapes_zone,
                toolbar_zone,
            );
        }
        initialized.set(true);
    }

    // Recover the browser autosave, if one exists and autosave is enabled.
    if !is_tauri && settings.get_untracked().autosave {
        if let Some(content) = crate::storage::load_autosave() {
            if let Ok(restored) = skea::load_from_str(&content) {
                if !restored.is_empty() {
                    doc.restore(restored);
                    notify::info(doc.notifications, "Restored the autosaved drawing.");
                }
            }
        }
    }

    // Persist settings whenever they change after startup.
    create_effect(move |_| {
        let s = settings.get();
        let dir = save_dir.get();
        set_active_save_dir(dir.clone());
        if initialized.get() {
            let content = settings_to_toml(&s, dir.as_deref());
            if is_tauri {
                spawn_local(async move {
                    let _ = tauri_bridge::save_settings(&content).await;
                });
            } else {
                crate::storage::save_settings(&content);
            }
        }
    });

    // Keep `data-theme` synced on `<html>` so body and fixed overlays inherit it.
    let theme_memo = create_memo(move |_| settings.with(|s| s.theme));
    create_effect(move |_| {
        let theme = theme_memo.get();
        if let Some(root) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.document_element())
        {
            let _ = root.set_attribute("data-theme", theme.attr());
        }
    });

    initialized
}

/// Debounced autosave effect: writes to the active `.skea` path on desktop
/// (prompting once if untitled) or to browser `localStorage`.
pub fn register_autosave(
    is_tauri: bool,
    doc: DocContext,
    settings: RwSignal<CanvasSettings>,
    initialized: RwSignal<bool>,
) {
    let scene = doc.scene;
    let saved_path = doc.saved_path;
    let autosave_enabled = create_memo(move |_| settings.with(|s| s.autosave));
    let autosave_generation = create_rw_signal(0_u64);
    let autosave_prompted = create_rw_signal(false);
    let autosave_was_on = create_rw_signal(settings.get_untracked().autosave);
    let was_initialized = create_rw_signal(initialized.get_untracked());
    let autosave_timer: Rc<RefCell<Option<TimeoutHandle>>> = Rc::new(RefCell::new(None));
    {
        let autosave_timer = autosave_timer.clone();
        on_cleanup(move || {
            if let Some(handle) = autosave_timer.borrow_mut().take() {
                handle.clear();
            }
        });
    }

    create_effect(move |_| {
        let is_initialized = initialized.get();
        let autosave_on = autosave_enabled.get();
        if !is_initialized {
            autosave_was_on.set(autosave_on);
            was_initialized.set(false);
            if let Some(handle) = autosave_timer.borrow_mut().take() {
                handle.clear();
            }
            return;
        }
        let just_initialized = !was_initialized.get_untracked();
        was_initialized.set(true);
        if just_initialized {
            autosave_was_on.set(autosave_on);
        }

        scene.with(|_| ());
        saved_path.with(|_| ());
        if saved_path.with_untracked(Option::is_some) {
            autosave_prompted.set(false);
        }
        if autosave_on && !autosave_was_on.get_untracked() {
            autosave_prompted.set(false);
            if is_tauri {
                let path_opt = saved_path.get_untracked();
                let doc = doc.clone();
                let notifications = doc.notifications;
                spawn_local(async move {
                    let file_exists = match path_opt.as_deref() {
                        Some(p) => tauri_bridge::file_exists(p).await,
                        None => false,
                    };
                    if !file_exists {
                        file_ops::file_save_with(
                            doc.clone(),
                            Rc::new(move |saved| {
                                if !saved {
                                    settings.update(|s| s.autosave = false);
                                    notify::error(
                                        notifications,
                                        "Autosave could not save this drawing.",
                                    );
                                }
                            }),
                        );
                    }
                });
            }
        }
        autosave_was_on.set(autosave_on);
        if let Some(handle) = autosave_timer.borrow_mut().take() {
            handle.clear();
        }
        if !autosave_on {
            return;
        }
        let generation = autosave_generation.get_untracked().wrapping_add(1);
        autosave_generation.set(generation);
        let doc = doc.clone();
        let timer_slot = autosave_timer.clone();
        if let Ok(handle) = set_timeout_with_handle(
            move || {
                *timer_slot.borrow_mut() = None;
                if autosave_generation.get_untracked() != generation || !doc.is_dirty_now() {
                    return;
                }
                let (saved, serialized) = doc.scene.with_untracked(|scene| {
                    (
                        crate::model::SceneBaseline::capture(scene),
                        skea::save_to_string(scene),
                    )
                });
                let content = match serialized {
                    Ok(content) => content,
                    Err(e) => {
                        notify::error(doc.notifications, format!("Could not autosave: {e}"));
                        return;
                    }
                };
                if !is_tauri {
                    if crate::storage::save_autosave(&content) {
                        doc.mark_saved(None, saved);
                        notify::success(doc.notifications, "Autosaved");
                    } else {
                        notify::error(doc.notifications, "Could not autosave to browser storage.");
                    }
                    return;
                }
                let Some(path) = saved_path.get_untracked() else {
                    if !autosave_prompted.get_untracked() {
                        autosave_prompted.set(true);
                        let notifications = doc.notifications;
                        file_ops::file_save_with(
                            doc.clone(),
                            Rc::new(move |saved| {
                                if !saved {
                                    settings.update(|s| s.autosave = false);
                                    notify::error(
                                        notifications,
                                        "Autosave could not save this drawing.",
                                    );
                                }
                            }),
                        );
                    }
                    return;
                };
                let notifications = doc.notifications;
                let generation = doc.generation_now();
                let path_before = doc.path_now();
                spawn_local(async move {
                    match tauri_bridge::save_skea(&path, &content).await {
                        Ok(()) => {
                            doc.mark_saved_for(generation, path_before, Some(path), saved);
                            notify::success(notifications, "Autosaved");
                        }
                        Err(e) => {
                            if doc.generation_now() == generation && doc.path_now() == path_before {
                                notify::error(notifications, format!("Could not autosave: {e}"));
                            }
                        }
                    }
                });
            },
            Duration::from_millis(800),
        ) {
            *autosave_timer.borrow_mut() = Some(handle);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::file_name_from_path;

    #[test]
    fn extracts_filename_across_posix_and_windows_paths() {
        assert_eq!(
            file_name_from_path("/home/user/Drawings/plan.skea"),
            Some("plan.skea")
        );
        assert_eq!(
            file_name_from_path("C:\\Users\\Alice\\Drawings\\plan.skea"),
            Some("plan.skea")
        );
        assert_eq!(
            file_name_from_path("C:/Users/Alice/Drawings/plan.skea"),
            Some("plan.skea")
        );
        assert_eq!(file_name_from_path("plan.skea"), Some("plan.skea"));
        assert_eq!(
            file_name_from_path("/home/user/plan.skea/"),
            Some("plan.skea")
        );
        assert_eq!(file_name_from_path(""), None);
        assert_eq!(file_name_from_path("/"), None);
        assert_eq!(file_name_from_path("C:\\"), None);
        assert_eq!(file_name_from_path("C:/"), None);
    }
}
