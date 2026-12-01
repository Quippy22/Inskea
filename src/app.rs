use std::rc::Rc;

use crate::canvas::settings::CanvasSettings;
use crate::canvas::{Canvas, CanvasMode, CropExportCallback, PendingPlacement, Viewport};
use crate::document::{DocContext, PendingAction, RequestAction};
use crate::edit_ops::{self, Clipboard};
use crate::hotkeys::{register_hotkeys, HotkeysContext, ShortcutsModal};
use crate::model::{
    ChangeSet, ChartStyle, Color, ConnectorVariant, ElementId, ElementStyle, FrameStyle, LineStyle,
    Point, Scene,
};
use crate::skea;
use crate::tauri_bridge;
use crate::ui::chart_import::{is_tabular_file, is_tabular_path, ChartImport};
use crate::ui::components::{StylingPanel, StylingPanelContext};
use crate::ui::dock::{Dock, Tool};
use crate::ui::image_import::ImageImport;
use crate::ui::notify::{self, Toasts};
use crate::ui::settings::{set_active_save_dir, settings_from_toml, settings_to_toml};
use crate::ui::styles;
use crate::ui::{
    align_dragged_panel, animate_snap_transition, clean_dragged_panel, detect_snap_zone, file_ops,
    grip_line_horizontal, grip_line_vertical, shapes_container_class, CanvasStatus,
    CatalogueContext, CatalogueContextMenu, CatalogueTab, ChartDataEditor, DeleteUndoBanner,
    DraggedPanel, FrameReaderOverlay, FramesContext, FramesContextMenu, MainMenu, MainMenuButton,
    MainMenuContext, OpeningScreen, PanelSnapHighlight, PanelZone, SaveSnippetDialog,
    SelectionContextMenu, SettingsPanel, ThemePicker, ToolBar, UnsavedChangesDialog,
    WelcomeOverlay, WhatsNewModal,
};
use crate::util::window_size;
use leptos::*;
use std::time::Duration;
use wasm_bindgen::JsCast;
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

/// Whether a drag carries files (as opposed to text or a link).
fn has_files(event: &leptos::ev::DragEvent) -> bool {
    event
        .data_transfer()
        .map(|data| {
            data.types()
                .iter()
                .any(|kind| kind.as_string().as_deref() == Some("Files"))
        })
        .unwrap_or(false)
}

#[component]
pub fn App() -> impl IntoView {
    let cursor_screen = create_rw_signal((0.0_f64, 0.0_f64));
    let cursor_world = create_rw_signal(Point::new(0.0, 0.0));
    let viewport = create_rw_signal(Viewport::default());

    let selected_tool = create_rw_signal(Tool::Rectangle);
    let selected_color = create_rw_signal(Color::new(Color::WHITE));
    let canvas_mode = create_rw_signal(CanvasMode::Select);

    let scene = create_rw_signal(Scene::new());
    let selected_ids = create_rw_signal(Vec::<ElementId>::new());
    let eraser_active = create_rw_signal(false);
    let shortcuts_open = create_rw_signal(false);
    let theme_open = create_rw_signal(false);
    let whats_new_open = create_rw_signal(false);
    let main_menu_open = create_rw_signal(false);

    {
        let current_version = env!("CARGO_PKG_VERSION");
        let last_seen = crate::storage::load_last_seen_version();
        if last_seen.as_deref() != Some(current_version) {
            whats_new_open.set(true);
            crate::storage::save_last_seen_version(current_version);
        }
    }

    let export_crop_active = create_rw_signal(false);
    let on_crop_export = create_rw_signal::<Option<CropExportCallback>>(None);
    let on_text_commit = create_rw_signal::<Option<Rc<dyn Fn()>>>(None);

    let settings = create_rw_signal(CanvasSettings::default());
    let save_dir = create_rw_signal::<Option<String>>(None);

    let clipboard = create_rw_signal(Clipboard::default());

    let tools_zone = create_rw_signal(settings.get_untracked().tools_zone);
    let shapes_zone = create_rw_signal(settings.get_untracked().shapes_zone);
    let toolbar_zone = create_rw_signal(settings.get_untracked().toolbar_zone);
    let active_drag = create_rw_signal::<Option<(DraggedPanel, Option<PanelZone>)>>(None);

    if let Some((tz, sz, tb)) = crate::storage::load_panel_zones() {
        tools_zone.set(tz);
        shapes_zone.set(sz);
        toolbar_zone.set(tb);
        settings.update(|s| {
            s.tools_zone = tz;
            s.shapes_zone = sz;
            s.toolbar_zone = tb;
        });
    }

    let on_panel_zone_changed: Rc<dyn Fn()> = Rc::new({
        let tools_zone = tools_zone;
        let shapes_zone = shapes_zone;
        let toolbar_zone = toolbar_zone;
        let settings = settings;
        move || {
            let tz = tools_zone.get_untracked();
            let sz = shapes_zone.get_untracked();
            let tb = toolbar_zone.get_untracked();
            settings.update(|s| {
                s.tools_zone = tz;
                s.shapes_zone = sz;
                s.toolbar_zone = tb;
            });
            crate::storage::save_panel_zones(tz, sz, tb);
        }
    });

    create_effect(move |_| {
        let s = settings.get();
        if tools_zone.get_untracked() != s.tools_zone {
            tools_zone.set(s.tools_zone);
        }
        if shapes_zone.get_untracked() != s.shapes_zone {
            shapes_zone.set(s.shapes_zone);
        }
        if toolbar_zone.get_untracked() != s.toolbar_zone {
            toolbar_zone.set(s.toolbar_zone);
        }
    });

    let is_shapes_dragging = create_rw_signal(false);
    let shapes_grab_ratio = create_rw_signal((0.5f64, 0.5f64));
    let shapes_panel_ref = create_node_ref::<html::Div>();
    let shapes_grip_ref = create_node_ref::<html::Div>();

    let shapes_effective_zone = Signal::derive(move || {
        if let Some((DraggedPanel::Shapes, Some(target))) = active_drag.get() {
            target
        } else {
            shapes_zone.get()
        }
    });

    let on_shapes_grip_pointerdown = move |ev: web_sys::PointerEvent| {
        if ev.button() != 0 {
            return;
        }
        ev.prevent_default();
        ev.stop_propagation();

        let cx = ev.client_x() as f64;
        let cy = ev.client_y() as f64;

        if let (Some(panel_div), Some(grip_div)) = (shapes_panel_ref.get(), shapes_grip_ref.get()) {
            let grip_raw: &web_sys::HtmlElement = &grip_div;
            let panel_raw: &web_sys::HtmlElement = &panel_div;
            let grip_rect = grip_raw.get_bounding_client_rect();
            let rx = if grip_rect.width() > 0.0 {
                ((cx - grip_rect.left()) / grip_rect.width()).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let ry = if grip_rect.height() > 0.0 {
                ((cy - grip_rect.top()) / grip_rect.height()).clamp(0.0, 1.0)
            } else {
                0.5
            };
            shapes_grab_ratio.set((rx, ry));
            align_dragged_panel(panel_raw, grip_raw, cx, cy, rx, ry);
        }

        is_shapes_dragging.set(true);
        active_drag.set(Some((DraggedPanel::Shapes, None)));
    };

    let _ = window_event_listener(leptos::ev::pointermove, move |ev: web_sys::PointerEvent| {
        if !is_shapes_dragging.get_untracked() {
            return;
        }
        let cx = ev.client_x() as f64;
        let cy = ev.client_y() as f64;
        let (rx, ry) = shapes_grab_ratio.get_untracked();

        let win_size = window_size();
        let snap = detect_snap_zone(cx, cy, win_size.x, win_size.y);
        let prev_snap = match active_drag.get_untracked() {
            Some((DraggedPanel::Shapes, s)) => s,
            _ => None,
        };
        let snap_changed = snap != prev_snap;

        if let (Some(panel_div), Some(grip_div)) = (shapes_panel_ref.get(), shapes_grip_ref.get()) {
            let panel_raw: &web_sys::HtmlElement = &panel_div;
            let grip_raw: &web_sys::HtmlElement = &grip_div;
            align_dragged_panel(panel_raw, grip_raw, cx, cy, rx, ry);

            if snap_changed {
                active_drag.set(Some((DraggedPanel::Shapes, snap)));
                let panel_clone = panel_raw.clone();
                let grip_clone = grip_raw.clone();
                leptos::leptos_dom::helpers::request_animation_frame(move || {
                    align_dragged_panel(&panel_clone, &grip_clone, cx, cy, rx, ry);
                });
            }
        } else if snap_changed {
            active_drag.set(Some((DraggedPanel::Shapes, snap)));
        }
    });

    {
        let on_panel_zone_changed = on_panel_zone_changed.clone();
        let _ = window_event_listener(leptos::ev::pointerup, move |_ev: web_sys::PointerEvent| {
            if !is_shapes_dragging.get_untracked() {
                return;
            }
            is_shapes_dragging.set(false);

            let target_zone = match active_drag.get_untracked() {
                Some((DraggedPanel::Shapes, Some(target))) => Some(target),
                _ => None,
            };

            if let Some(div) = shapes_panel_ref.get() {
                let raw: &web_sys::HtmlElement = &div;
                let from_rect = clean_dragged_panel(raw);

                if let Some(new_zone) = target_zone {
                    if new_zone != shapes_zone.get_untracked() {
                        shapes_zone.set(new_zone);
                        on_panel_zone_changed();
                    }
                }
                active_drag.set(None);

                animate_snap_transition(raw, &from_rect);
            } else {
                active_drag.set(None);
            }
        });
    }

    let undo_stack = create_rw_signal(Vec::<ChangeSet>::new());
    let redo_stack = create_rw_signal(Vec::<ChangeSet>::new());

    let push_snapshot: Rc<dyn Fn()> = Rc::new(move || {
        let mut sealed = None;
        if scene.with_untracked(|s| s.has_pending()) {
            scene.update(|s| sealed = s.seal_pending());
        }
        if let Some(changes) = sealed {
            undo_stack.update(|s| {
                s.push(changes);
                if s.len() > 100 {
                    s.remove(0);
                }
            });
        }
        redo_stack.set(Vec::new());
    });

    // Aborted interactions usually restore the scene themselves, leaving an
    // empty net change. If something did change (for example, emptying an
    // existing text), seal it so undo can restore it.
    let discard_snapshot = Rc::new(move || {
        let mut sealed = None;
        if scene.with_untracked(|s| s.has_pending()) {
            scene.update(|s| sealed = s.seal_pending());
        }
        if let Some(changes) = sealed {
            undo_stack.update(|s| {
                s.push(changes);
                if s.len() > 100 {
                    s.remove(0);
                }
            });
            redo_stack.set(Vec::new());
        }
    });

    let do_undo = {
        let scene = scene;
        let undo_stack = undo_stack;
        let redo_stack = redo_stack;
        move || {
            let had_pending = scene.with_untracked(|s| s.has_pending());
            let mut sealed = None;
            if had_pending {
                scene.update(|s| sealed = s.seal_pending());
            }
            if let Some(changes) = sealed {
                undo_stack.update(|s| {
                    s.push(changes);
                    if s.len() > 100 {
                        s.remove(0);
                    }
                });
            } else if had_pending {
                // The interaction touched elements but had no net effect.
                return;
            }

            let mut previous = None;
            undo_stack.update(|s| previous = s.pop());
            if let Some(changes) = previous {
                scene.update(|s| s.apply_change_set(&changes, false));
                redo_stack.update(|s| s.push(changes));
            }
        }
    };

    let do_redo = {
        let scene = scene;
        let undo_stack = undo_stack;
        let redo_stack = redo_stack;
        move || {
            let mut next = None;
            redo_stack.update(|s| next = s.pop());
            if let Some(changes) = next {
                scene.update(|s| s.apply_change_set(&changes, true));
                undo_stack.update(|s| {
                    s.push(changes);
                    if s.len() > 100 {
                        s.remove(0);
                    }
                });
            }
        }
    };

    // Pending changes are not on the undo stack yet; include them so the
    // button enables as soon as an action starts.
    let can_undo = Signal::derive(move || {
        undo_stack.with(|s| !s.is_empty()) || scene.with(|s| s.has_pending())
    });
    let can_redo = Signal::derive(move || redo_stack.with(|s| !s.is_empty()));

    let saved_path = create_rw_signal::<Option<String>>(None);

    let reset_history = {
        let undo_stack = undo_stack;
        let redo_stack = redo_stack;
        let scene = scene;
        Rc::new(move || {
            undo_stack.set(Vec::new());
            redo_stack.set(Vec::new());
            scene.update(|s| s.clear_pending());
        })
    };

    let baseline = create_rw_signal(Scene::new());
    let dirty = create_rw_signal(false);
    let notifications = create_rw_signal(Vec::new());

    let pending_placement = create_rw_signal::<Option<PendingPlacement>>(None);

    let catalogue = CatalogueContext {
        open: create_rw_signal(false),
        tab: create_rw_signal(CatalogueTab::Local),
        scene,
        selected_ids,
        viewport,
        canvas_mode,
        cursor_world,
        pending_placement,
        push_snapshot: push_snapshot.clone(),
        notifications,
        settings,
        pending: create_rw_signal(None),
        pending_name: create_rw_signal(String::new()),
        globals: create_rw_signal(Vec::new()),
        loading: create_rw_signal(false),
        menu: create_rw_signal(None),
        selection_menu: create_rw_signal(None),
    };
    catalogue.refresh_globals();

    let frames = FramesContext {
        open: create_rw_signal(false),
        scene,
        selected_ids,
        viewport,
        canvas_mode,
        selected_tool,
        eraser_active,
        push_snapshot: push_snapshot.clone(),
        notifications,
        settings,
        renaming_id: create_rw_signal(None),
        rename_draft: create_rw_signal(String::new()),
        read_mode_index: create_rw_signal(None),
        menu: create_rw_signal(None),
    };

    let on_save_snippet: Rc<dyn Fn()> = {
        let catalogue = catalogue.clone();
        Rc::new(move || catalogue.begin_save())
    };
    let on_canvas_menu: Rc<dyn Fn(f64, f64)> = {
        let selection_menu = catalogue.selection_menu;
        Rc::new(move |x, y| selection_menu.set(Some((x, y))))
    };

    let clear_autosave = Rc::new(|| {
        if !tauri_bridge::is_tauri() {
            crate::storage::clear_autosave();
        }
    });

    let doc = DocContext {
        scene,
        saved_path,
        selected_ids,
        baseline,
        dirty,
        show_welcome: create_rw_signal(true),
        notifications,
        generation: create_rw_signal(0_u32),
        reset_history: reset_history.clone(),
        clear_autosave,
    };

    let is_tauri = tauri_bridge::is_tauri();

    // ── Default style for new shapes (draw-mode panel changes) ────────────
    let default_style = create_rw_signal(ElementStyle {
        stroke_color: selected_color.get_untracked(),
        ..Default::default()
    });
    let default_line_style = create_rw_signal(LineStyle::default());
    let default_connector_variant = create_rw_signal(ConnectorVariant::default());
    let default_chart_style = create_rw_signal(ChartStyle::default());
    let default_frame_style = create_rw_signal(FrameStyle::default());
    let chart_editing_id = create_rw_signal::<Option<ElementId>>(None);

    let image_import = ImageImport {
        doc: doc.clone(),
        viewport,
        canvas_mode,
        push_snapshot: push_snapshot.clone(),
    };

    let chart_import = ChartImport {
        doc: doc.clone(),
        viewport,
        canvas_mode,
        selected_tool,
        default_style,
        default_chart_style,
        push_snapshot: push_snapshot.clone(),
    };

    // Drawings, images, and CSV/TSV files arrive either from Tauri's OS drop event
    // (physical pixels) or, in a browser, from a DOM drop on the canvas.
    if is_tauri {
        let image_import = image_import.clone();
        let chart_import = chart_import.clone();
        let doc_drop = doc.clone();
        let push_snapshot_drop = push_snapshot.clone();
        tauri_bridge::on_file_drop(move |paths, position| {
            let at = position.map(|(x, y)| {
                let ratio = web_sys::window()
                    .map(|window| window.device_pixel_ratio())
                    .filter(|ratio| *ratio > 0.0)
                    .unwrap_or(1.0);
                let screen = Point::new(x / ratio, y / ratio);
                image_import
                    .viewport
                    .get_untracked()
                    .screen_to_world(screen, window_size())
            });
            let mut skea_paths = Vec::new();
            let mut csv_paths = Vec::new();
            let mut img_paths = Vec::new();
            for p in paths {
                if p.to_ascii_lowercase().ends_with(".skea") {
                    skea_paths.push(p);
                } else if is_tabular_path(&p) {
                    csv_paths.push(p);
                } else {
                    img_paths.push(p);
                }
            }
            for p in skea_paths {
                let doc = doc_drop.clone();
                let vp = image_import.viewport;
                let cm = image_import.canvas_mode;
                let ps = push_snapshot_drop.clone();
                let at = at;
                spawn_local(async move {
                    if let Ok(c) = tauri_bridge::load_skea(&p).await {
                        crate::ui::file_ops::import_drawing_from_str(&doc, vp, cm, &ps, &c, at);
                    }
                });
            }
            if !csv_paths.is_empty() {
                chart_import.import_paths(csv_paths, at);
            }
            if !img_paths.is_empty() {
                image_import.import_paths(img_paths, at);
            }
        });
    } else {
        let image_import_drag = image_import.clone();
        let chart_import_drag = chart_import.clone();
        let doc_drag = doc.clone();
        let push_snapshot_drag = push_snapshot.clone();
        let _ = window_event_listener(leptos::ev::dragover, move |event: leptos::ev::DragEvent| {
            if has_files(&event) {
                event.prevent_default();
            }
        });
        let _ = window_event_listener(leptos::ev::drop, move |event: leptos::ev::DragEvent| {
            if !has_files(&event) {
                return;
            }
            event.prevent_default();
            let Some(list) = event.data_transfer().and_then(|data| data.files()) else {
                return;
            };
            let files: Vec<web_sys::File> = (0..list.length())
                .filter_map(|index| list.item(index))
                .collect();
            if files.is_empty() {
                return;
            }
            let screen = Point::new(event.client_x() as f64, event.client_y() as f64);
            let at = image_import_drag
                .viewport
                .get_untracked()
                .screen_to_world(screen, window_size());
            let mut skea_files = Vec::new();
            let mut csv_files = Vec::new();
            let mut img_files = Vec::new();
            for f in files {
                if f.name().to_ascii_lowercase().ends_with(".skea") {
                    skea_files.push(f);
                } else if is_tabular_file(&f) {
                    csv_files.push(f);
                } else {
                    img_files.push(f);
                }
            }
            for f in skea_files {
                let doc = doc_drag.clone();
                let vp = image_import_drag.viewport;
                let cm = image_import_drag.canvas_mode;
                let ps = push_snapshot_drag.clone();
                let at = at;
                let Ok(reader) = web_sys::FileReader::new() else {
                    continue;
                };
                let reader_c = reader.clone();
                let on_load = wasm_bindgen::closure::Closure::wrap(Box::new(move || {
                    if let Ok(val) = reader_c.result() {
                        if let Some(text) = val.as_string() {
                            crate::ui::file_ops::import_drawing_from_str(
                                &doc,
                                vp,
                                cm,
                                &ps,
                                &text,
                                Some(at),
                            );
                        }
                    }
                })
                    as Box<dyn FnMut()>);
                reader.set_onload(Some(on_load.as_ref().unchecked_ref()));
                on_load.forget();
                let _ = reader.read_as_text(&f);
            }
            if !csv_files.is_empty() {
                chart_import_drag.import_files(csv_files, Some(at));
            }
            if !img_files.is_empty() {
                image_import_drag.import_files(img_files, Some(at));
            }
        });
    }

    // Smart paste of images, text, elements, and tabular data onto the canvas.
    {
        let chart_import_paste = chart_import.clone();
        let image_import_paste = image_import.clone();
        let doc_paste = doc.clone();
        let push_snapshot_paste = push_snapshot.clone();
        let viewport_paste = viewport;
        let cursor_world_paste = cursor_world;
        let canvas_mode_paste = canvas_mode;
        let default_style_paste = default_style;
        let clipboard_paste = clipboard;
        let _ = window_event_listener(leptos::ev::paste, move |event: web_sys::Event| {
            // Do not intercept paste when typing inside an <input> or <textarea>.
            if let Some(target) = event.target() {
                if let Some(el) = target.dyn_ref::<web_sys::Element>() {
                    let tag = el.tag_name().to_ascii_uppercase();
                    if tag == "INPUT" || tag == "TEXTAREA" {
                        return;
                    }
                }
            }
            let Ok(data_val) = js_sys::Reflect::get(&event, &"clipboardData".into()) else {
                return;
            };
            let Some(data) = data_val.dyn_ref::<web_sys::DataTransfer>() else {
                return;
            };

            let target_point = {
                let vp = viewport_paste.get_untracked();
                let visible = vp.visible_rect(window_size());
                let cur = cursor_world_paste.get_untracked();
                if visible.contains_point(cur) && cur != Point::default() {
                    cur
                } else {
                    visible.center()
                }
            };

            // 1. Check for pasted image files (e.g. screenshots from clipboard)
            let mut img_files = Vec::new();
            if let Some(file_list) = data.files() {
                for i in 0..file_list.length() {
                    if let Some(f) = file_list.item(i) {
                        if f.type_().starts_with("image/") {
                            img_files.push(f);
                        }
                    }
                }
            }
            if img_files.is_empty() {
                let items = data.items();
                for i in 0..items.length() {
                    if let Some(item) = items.get(i) {
                        if item.kind() == "file" && item.type_().starts_with("image/") {
                            if let Ok(Some(file)) = item.get_as_file() {
                                img_files.push(file);
                            }
                        }
                    }
                }
            }
            if !img_files.is_empty() {
                event.prevent_default();
                image_import_paste.import_files(img_files, Some(target_point));
                return;
            }

            // 2. Check for text data (Inskea elements payload, tabular charts, or text element)
            if let Ok(text) = data.get_data("text/plain") {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    // 2a. Check if it's serialized Inskea elements
                    if let Ok(payload) = serde_json::from_str::<edit_ops::ClipboardPayload>(trimmed)
                    {
                        if payload.inskea_clipboard && !payload.elements.is_empty() {
                            event.prevent_default();
                            edit_ops::paste_elements(
                                doc_paste.scene,
                                payload.elements,
                                &payload.groups,
                                doc_paste.selected_ids,
                                &push_snapshot_paste,
                                target_point,
                            );
                            canvas_mode_paste.set(CanvasMode::Select);
                            doc_paste.show_welcome.set(false);
                            notify::info(doc_paste.notifications, "Pasted elements");
                            return;
                        }
                    }

                    // 2b. Check for tabular text for charts
                    if chart_import_paste.import_tabular_text(&text, None, Some(target_point)) {
                        event.prevent_default();
                        return;
                    }

                    // 2c. Paste as a text element!
                    event.prevent_default();
                    let new_id =
                        edit_ops::mutate_scene(doc_paste.scene, &push_snapshot_paste, |s| {
                            edit_ops::paste_text_to_scene(
                                s,
                                &text,
                                target_point,
                                default_style_paste.get_untracked(),
                            )
                        });
                    if let Some(id) = new_id {
                        doc_paste.selected_ids.set(vec![id]);
                        canvas_mode_paste.set(CanvasMode::Select);
                        doc_paste.show_welcome.set(false);
                        notify::info(doc_paste.notifications, "Pasted text");
                    }
                    return;
                }
            }

            // 3. Fallback: if clipboardData was empty, check internal clipboard
            let internal_count_before = doc_paste.scene.with_untracked(|s| s.element_count());
            edit_ops::paste_clipboard(
                doc_paste.scene,
                clipboard_paste,
                doc_paste.selected_ids,
                &push_snapshot_paste,
                cursor_world_paste,
            );
            if doc_paste.scene.with_untracked(|s| s.element_count()) > internal_count_before {
                event.prevent_default();
                canvas_mode_paste.set(CanvasMode::Select);
                doc_paste.show_welcome.set(false);
                notify::info(doc_paste.notifications, "Pasted");
            }
        });
    }

    // Actions that replace or discard the document ask for confirmation when
    // there are unsaved edits. The action itself is stored so it can run after
    // the dialog resolves.
    let pending_action = create_rw_signal::<Option<PendingAction>>(None);
    let request_action: RequestAction = {
        let doc = doc.clone();
        Rc::new(move |action: PendingAction| {
            if doc.is_dirty_now() {
                pending_action.set(Some(action));
            } else {
                (action.run)();
            }
        })
    };

    if is_tauri {
        let request = request_action.clone();
        tauri_bridge::on_close_requested(move || {
            // Text edits live outside the scene until committed; flush one so
            // the dirty check below sees it.
            if let Some(commit) = on_text_commit.get_untracked() {
                commit();
            }
            request(PendingAction {
                label: "close Inskea",
                run: Rc::new(tauri_bridge::close_window),
            });
        });

        // A drawing passed on the command line, or forwarded by a second
        // instance, opens through the same unsaved-changes guard.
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
        let listener_open = open_file.clone();
        tauri_bridge::on_open_file(move |path| listener_open(path));
    } else if let Some(window) = web_sys::window() {
        let doc = doc.clone();
        let handler = wasm_bindgen::closure::Closure::wrap(Box::new(
            move |event: web_sys::BeforeUnloadEvent| {
                if let Some(commit) = on_text_commit.get_untracked() {
                    commit();
                }
                if doc.is_dirty_now() {
                    event.prevent_default();
                    event.set_return_value("You have unsaved changes.");
                }
            },
        ) as Box<dyn FnMut(_)>);
        let _ = window
            .add_event_listener_with_callback("beforeunload", handler.as_ref().unchecked_ref());
        handler.forget();
    }

    let dialog_save = {
        let doc = doc.clone();
        Callback::new(move |_: ()| {
            let doc = doc.clone();
            file_ops::file_save_with(
                doc,
                Rc::new(move |saved| {
                    if let Some(action) = pending_action.get_untracked() {
                        if saved {
                            pending_action.set(None);
                            (action.run)();
                        }
                    }
                }),
            );
        })
    };
    let dialog_discard = Callback::new(move |_: ()| {
        if let Some(action) = pending_action.get_untracked() {
            pending_action.set(None);
            (action.run)();
        }
    });
    let dialog_cancel = Callback::new(move |_: ()| pending_action.set(None));

    let main_menu = MainMenuContext::new(
        main_menu_open,
        doc.clone(),
        request_action.clone(),
        settings,
        save_dir,
        theme_open,
        shortcuts_open,
        whats_new_open,
    );
    let main_menu_settings_open = main_menu.settings_open;
    let main_menu_pending_delete = main_menu.pending_delete;

    // Escape dismisses the unsaved-changes, save-snippet, shortcuts, what's new,
    // theme picker, and main menu overlays. Canvas shortcuts stay quiet while any
    // blocking overlay is open.
    let snippet_open = catalogue.pending;
    let read_mode_index = frames.read_mode_index;
    let modal_open = Signal::derive(move || {
        pending_action.get().is_some()
            || theme_open.get()
            || snippet_open.get().is_some()
            || read_mode_index.get().is_some()
            || whats_new_open.get()
            || main_menu_open.get()
    });
    {
        let catalogue_escape = catalogue.clone();
        let frames_escape = frames.clone();
        let main_menu_escape = main_menu.clone();
        let _ = window_event_listener(leptos::ev::keydown, move |ev: leptos::ev::KeyboardEvent| {
            if ev.key() != "Escape" {
                return;
            }
            if pending_action.get_untracked().is_some() {
                ev.prevent_default();
                dialog_cancel.call(());
            } else if shortcuts_open.get_untracked() {
                ev.prevent_default();
                shortcuts_open.set(false);
            } else if whats_new_open.get_untracked() {
                ev.prevent_default();
                whats_new_open.set(false);
            } else if theme_open.get_untracked() {
                ev.prevent_default();
                theme_open.set(false);
            } else if main_menu_pending_delete.get_untracked().is_some() {
                ev.prevent_default();
                main_menu_pending_delete.set(None);
            } else if main_menu_escape.dismiss_card_menu() {
                ev.prevent_default();
            } else if main_menu_settings_open.get_untracked() {
                ev.prevent_default();
                main_menu_settings_open.set(false);
            } else if main_menu_open.get_untracked() {
                ev.prevent_default();
                main_menu_escape.close_menu();
            } else if catalogue_escape.pending.get_untracked().is_some() {
                ev.prevent_default();
                catalogue_escape.cancel_save();
            } else if catalogue_escape.menu.get_untracked().is_some() {
                ev.prevent_default();
                catalogue_escape.menu.set(None);
            } else if frames_escape.menu.get_untracked().is_some() {
                ev.prevent_default();
                frames_escape.menu.set(None);
            } else if catalogue_escape.selection_menu.get_untracked().is_some() {
                ev.prevent_default();
                catalogue_escape.selection_menu.set(None);
            }
        });
    }

    let snippet_local = {
        let catalogue = catalogue.clone();
        Callback::new(move |_: ()| catalogue.save_local())
    };
    let snippet_global = {
        let catalogue = catalogue.clone();
        Callback::new(move |_: ()| catalogue.save_global())
    };
    let snippet_cancel = {
        let catalogue = catalogue.clone();
        Callback::new(move |_: ()| catalogue.cancel_save())
    };

    // Window title: the file name plus a `*` while the scene differs from
    // what was last written to disk.
    {
        let saved_path = saved_path;
        create_effect(move |_| {
            let is_dirty = dirty.get();
            let name = saved_path
                .get()
                .as_deref()
                .and_then(|path| std::path::Path::new(path).file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("Untitled")
                .to_string();
            let title = format!("{name}{} - Inskea", if is_dirty { " *" } else { "" });
            update_window_title(&title);
        });
    }

    // Re-derive the dirty flag shortly after edits settle. Comparing the
    // whole scene is too heavy for drag frames, but cheap at this cadence.
    {
        let doc = doc.clone();
        let dirty_generation = create_rw_signal(0_u64);
        create_effect(move |_| {
            scene.with(|_| ());
            let generation = dirty_generation.get_untracked().wrapping_add(1);
            dirty_generation.set(generation);
            let doc = doc.clone();
            set_timeout(
                move || {
                    if dirty_generation.get_untracked() == generation {
                        dirty.set(doc.is_dirty_now());
                    }
                },
                Duration::from_millis(250),
            );
        });
    }

    let ctx = HotkeysContext {
        canvas_mode,
        selected_tool,
        eraser_active,
        doc: doc.clone(),
        main_menu: main_menu.clone(),
        clipboard,
        cursor_world,
        shortcuts_open,
        modal_open,
        unsaved_open: Signal::derive(move || pending_action.get().is_some()),
        push_snapshot: push_snapshot.clone(),
        do_undo: Rc::new(do_undo),
        do_redo: Rc::new(do_redo),
    };

    // The welcome overlay hides on the first interaction. These listeners are
    // registered before the hotkeys so that Ctrl+N, which resets the document,
    // finishes with the overlay visible again.
    {
        let show_welcome = doc.show_welcome;
        let _ = window_event_listener(leptos::ev::pointerdown, move |_| show_welcome.set(false));
        let _ = window_event_listener(leptos::ev::keydown, move |_| show_welcome.set(false));
        let _ = window_event_listener(leptos::ev::wheel, move |_| show_welcome.set(false));
    }

    register_hotkeys(ctx);

    let initialized = create_rw_signal(false);

    if is_tauri {
        crate::fonts::ensure_fonts_installed();
        let doc_start = doc.clone();
        let request_start = request_action.clone();
        spawn_local(async move {
            if let Ok(content) = tauri_bridge::load_settings().await {
                if let Some((loaded_settings, loaded_dir)) = settings_from_toml(&content) {
                    settings.set(loaded_settings);
                    save_dir.set(loaded_dir.clone());
                    set_active_save_dir(loaded_dir);
                    tools_zone.set(loaded_settings.tools_zone);
                    shapes_zone.set(loaded_settings.shapes_zone);
                    toolbar_zone.set(loaded_settings.toolbar_zone);
                }
            }
            if let Some(path) = tauri_bridge::startup_file().await {
                request_start(PendingAction {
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
            if let Some((loaded_settings, loaded_dir)) = settings_from_toml(&content) {
                settings.set(loaded_settings);
                save_dir.set(loaded_dir.clone());
                set_active_save_dir(loaded_dir);
                tools_zone.set(loaded_settings.tools_zone);
                shapes_zone.set(loaded_settings.shapes_zone);
                toolbar_zone.set(loaded_settings.toolbar_zone);
            }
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

    // The palette lives on `<html>` so `body` and every fixed overlay inherit
    // the same custom properties. The root view also sets the attribute, which
    // makes theme switches immediate even before this effect runs.
    create_effect(move |_| {
        let theme = settings.with(|s| s.theme);
        if let Some(root) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.document_element())
        {
            let _ = root.set_attribute("data-theme", theme.attr());
        }
    });

    // ── Autosave ───────────────────────────────────────────────────────────
    // Writes the scene back a moment after the last change so a burst of edits
    // collapses into one save. On desktop it targets the document path (and
    // asks for one once if there is none); in the browser it targets
    // localStorage so a reload restores the drawing.
    let autosave_generation = create_rw_signal(0_u64);
    let autosave_prompted = create_rw_signal(false);
    let autosave_was_on = create_rw_signal(false);
    let autosave_doc = doc.clone();
    create_effect(move |_| {
        // Track the inputs without cloning the scene on every drag frame;
        // the deep clone only happens once per debounced save.
        scene.with(|_| ());
        saved_path.with(|_| ());
        if saved_path.get_untracked().is_some() {
            autosave_prompted.set(false);
        }
        let autosave_on = settings.get().autosave;
        // Turning autosave on when no file exists should prompt Save As immediately.
        if autosave_on && !autosave_was_on.get_untracked() {
            autosave_prompted.set(false);
            if is_tauri {
                let path_opt = saved_path.get_untracked();
                let doc = autosave_doc.clone();
                let settings = settings;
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
        if !autosave_on {
            return;
        }
        let generation = autosave_generation.get_untracked().wrapping_add(1);
        autosave_generation.set(generation);
        let doc = autosave_doc.clone();
        set_timeout(
            move || {
                if autosave_generation.get_untracked() != generation {
                    return;
                }
                if !doc.is_dirty_now() {
                    return;
                }
                let saved = doc.scene.get_untracked();
                let content = match skea::save_to_string(&saved) {
                    Ok(content) => content,
                    Err(e) => {
                        notify::error(doc.notifications, format!("Could not autosave: {e}"));
                        return;
                    }
                };
                if !is_tauri {
                    if crate::storage::save_autosave(&content) {
                        doc.mark_saved(None, saved);
                        notify::info(doc.notifications, "Autosaved");
                    } else {
                        notify::error(doc.notifications, "Could not autosave to browser storage.");
                    }
                    return;
                }
                let Some(path) = saved_path.get_untracked() else {
                    if !autosave_prompted.get_untracked() {
                        autosave_prompted.set(true);
                        let settings = settings;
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
                            notify::info(notifications, "Autosaved");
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
        );
    });

    create_effect(move |_| {
        let is_arrow = matches!(selected_tool.get(), Tool::Arrow);
        default_line_style.update(|ls| ls.has_end_arrowhead = is_arrow);
    });

    // Close the chart data editor if its target chart was deleted or deselected.
    create_effect(move |_| {
        let sel = selected_ids.get();
        if let Some(edit_id) = chart_editing_id.get() {
            let exists = scene.with(|s| {
                matches!(
                    s.element_by_id(edit_id),
                    Some(crate::model::Element::Chart(_))
                )
            });
            if !exists || !sel.contains(&edit_id) {
                chart_editing_id.set(None);
            }
        }
    });

    // ── Panel visibility ───────────────────────────────────────────────────
    let show_panel = Signal::derive(move || {
        if read_mode_index.get().is_some() {
            return false;
        }
        let mode = canvas_mode.get();
        if mode == CanvasMode::Select && !selected_ids.get().is_empty() {
            return true;
        }
        if mode == CanvasMode::Draw && !eraser_active.get() {
            return true;
        }
        false
    });

    view! {
        <div class="w-screen h-screen bg-bg text-fg" data-theme=move || settings.get().theme.attr()>
            <Canvas
                inputs=crate::canvas::CanvasInputs {
                    selected_ids,
                    cursor_screen,
                    cursor_world,
                    viewport,
                    selected_tool,
                    selected_color,
                    canvas_mode,
                    scene,
                    eraser_active,
                    settings,
                    hide_center: doc.show_welcome,
                    push_snapshot: push_snapshot.clone(),
                    discard_snapshot: discard_snapshot.clone(),
                    export_crop_active,
                    on_crop_export,
                    default_style,
                    default_line_style,
                    default_connector_variant,
                    default_chart_style,
                    default_frame_style,
                    chart_editing_id,
                    theme_open,
                    modal_open,
                    on_context_menu: on_canvas_menu.clone(),
                    pending_placement,
                }
                on_text_commit=on_text_commit
                shortcuts_open=shortcuts_open
            />
            <WelcomeOverlay welcome=doc.show_welcome generation=doc.generation />
            <ToolBar
                doc=doc.clone()
                request_action=request_action.clone()
                viewport=viewport
                canvas_mode=canvas_mode
                selected_tool=selected_tool
                eraser_active=eraser_active
                on_undo=do_undo
                on_redo=do_redo
                can_undo=can_undo
                can_redo=can_redo
                export_crop_active=export_crop_active
                on_crop_export=on_crop_export
                shortcuts_open=shortcuts_open
                settings=settings
                image_import=image_import
                chart_import=chart_import.clone()
                zone=toolbar_zone
                active_drag=active_drag
                on_drop_snap=on_panel_zone_changed.clone()
            />
            <PanelSnapHighlight
                active_drag=active_drag.into()
                tools_zone=tools_zone.into()
                shapes_zone=shapes_zone.into()
                toolbar_zone=toolbar_zone.into()
            />
            <Dock
                selected_tool=selected_tool
                canvas_mode=canvas_mode
                eraser_active=eraser_active
                zone=tools_zone
                shapes_zone=shapes_zone.into()
                toolbar_zone=toolbar_zone.into()
                active_drag=active_drag
                on_drop_snap=on_panel_zone_changed.clone()
            />
            <CanvasStatus scene=scene viewport=viewport />
            <MainMenuButton context=main_menu.clone() />
            <SettingsPanel
                settings=settings
                theme_open=theme_open
                catalogue=catalogue.clone()
                frames=frames.clone()
                request_action=request_action.clone()
            />
            <FrameReaderOverlay context=frames.clone() />
            <MainMenu context=main_menu.clone() />
            <ThemePicker open=theme_open settings=settings />
            <ShortcutsModal shortcuts_open=shortcuts_open />
            <WhatsNewModal open=whats_new_open />
            <UnsavedChangesDialog
                pending=pending_action
                on_save=dialog_save
                on_discard=dialog_discard
                on_cancel=dialog_cancel
            />
            <SaveSnippetDialog
                pending=catalogue.pending
                name=catalogue.pending_name
                on_local=snippet_local
                on_global=snippet_global
                on_cancel=snippet_cancel
            />
            <CatalogueContextMenu context=catalogue.clone() />
            <FramesContextMenu context=frames.clone() />
            <SelectionContextMenu
                context=catalogue.clone()
                chart_editing_id=chart_editing_id
                frames=frames.clone()
            />
            <ChartDataEditor
                scene=scene
                chart_editing_id=chart_editing_id
                viewport=viewport
                chart_import=chart_import.clone()
                push_snapshot=push_snapshot.clone()
            />
            <Toasts notifications=notifications />
            <DeleteUndoBanner context=main_menu.clone() />
            <OpeningScreen loaded=initialized.into() />

            <div
                node_ref=shapes_panel_ref
                class=move || shapes_container_class(shapes_zone.get(), tools_zone.get(), toolbar_zone.get())
                class:hidden=move || !show_panel.get()
            >
                <div class=move || {
                    let is_h = shapes_effective_zone.get().is_horizontal();
                    let layout = if is_h {
                        "flex flex-row items-center gap-2 p-1.5"
                    } else {
                        "flex flex-col p-2"
                    };
                    let anim = if is_shapes_dragging.get() {
                        ""
                    } else {
                        match shapes_effective_zone.get() {
                            PanelZone::Top | PanelZone::Bottom => "animate-panel-expand-y",
                            PanelZone::Left => "animate-panel-slide-left",
                            PanelZone::Right => "animate-panel-slide-right",
                        }
                    };
                    let transition = if is_shapes_dragging.get() { "" } else { "transition-all duration-200" };
                    format!("{} {} {} {}", styles::PANEL, layout, anim, transition)
                }>
                    <div
                        node_ref=shapes_grip_ref
                        class=move || {
                            if shapes_effective_zone.get().is_horizontal() {
                                "cursor-grab active:cursor-grabbing p-1.5 text-subtle/60 hover:text-fg select-none rounded flex items-center justify-center transition-colors group shrink-0"
                            } else {
                                "cursor-grab active:cursor-grabbing px-3 pt-2 pb-1 text-subtle/60 hover:text-fg select-none rounded-t-lg flex items-center justify-center transition-colors group shrink-0"
                            }
                        }
                        on:pointerdown=on_shapes_grip_pointerdown
                        title="Drag to move panel"
                    >
                        {move || {
                            if shapes_effective_zone.get().is_horizontal() {
                                grip_line_vertical().into_view()
                            } else {
                                grip_line_horizontal().into_view()
                            }
                        }}
                    </div>
                    <div class=move || if shapes_effective_zone.get().is_horizontal() { "px-1 flex items-center min-w-0" } else { "pb-2 px-3" }>
                        <StylingPanel context=StylingPanelContext {
                            scene,
                            selected_ids,
                            selected_tool,
                            default_style,
                            default_line_style,
                            default_connector_variant,
                            default_chart_style,
                            default_frame_style,
                            chart_editing_id,
                            viewport,
                            clipboard,
                            push_snapshot: push_snapshot.clone(),
                            canvas_mode,
                            cursor_world,
                            settings,
                            on_save_snippet: on_save_snippet.clone(),
                            notifications: doc.notifications,
                            zone: shapes_effective_zone,
                        } />
                    </div>
                </div>
            </div>
        </div>
    }
}
