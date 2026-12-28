use crate::canvas::{CanvasMode, Viewport};
use crate::document::DocContext;
use crate::edit_ops::{self, Clipboard};
use crate::model::{ElementStyle, Point};
use crate::tauri_bridge;
use crate::ui::chart_import::{is_tabular_file, is_tabular_path, ChartImport};
use crate::ui::file_ops;
use crate::ui::image_import::ImageImport;
use crate::ui::notify;
use crate::util::window_size;
use leptos::*;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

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

/// Register drag-and-drop handlers for `.skea` drawings, images, and CSV/TSV files.
/// Uses Tauri's native OS drop event (physical pixels) on desktop and DOM drag/drop
/// in the browser.
#[allow(clippy::too_many_arguments)]
pub fn register_file_drop(
    is_tauri: bool,
    doc: DocContext,
    image_import: ImageImport,
    chart_import: ChartImport,
    modal_open: Signal<bool>,
    shortcuts_open: RwSignal<bool>,
    push_snapshot: Rc<dyn Fn()>,
) {
    if is_tauri {
        tauri_bridge::on_file_drop(move |paths, position| {
            if modal_open.get_untracked() || shortcuts_open.get_untracked() {
                return;
            }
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
                let doc = doc.clone();
                let vp = image_import.viewport;
                let cm = image_import.canvas_mode;
                let ps = push_snapshot.clone();
                spawn_local(async move {
                    if let Ok(c) = tauri_bridge::load_skea(&p).await {
                        file_ops::import_drawing_from_str(&doc, vp, cm, &ps, &c, at);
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
        return;
    }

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
        if modal_open.get_untracked() || shortcuts_open.get_untracked() {
            return;
        }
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
        let at = image_import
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
            let doc = doc.clone();
            let vp = image_import.viewport;
            let cm = image_import.canvas_mode;
            let ps = push_snapshot.clone();
            spawn_local(async move {
                if let Ok(text) = crate::ui::browser_io::read_file_text(&f).await {
                    file_ops::import_drawing_from_str(&doc, vp, cm, &ps, &text, Some(at));
                }
            });
        }
        if !csv_files.is_empty() {
            chart_import.import_files(csv_files, Some(at));
        }
        if !img_files.is_empty() {
            image_import.import_files(img_files, Some(at));
        }
    });
}

/// Register smart paste of images, serialized Inskea elements, tabular chart data,
/// plain text, and internal clipboard fallback.
#[allow(clippy::too_many_arguments)]
pub fn register_paste(
    doc: DocContext,
    image_import: ImageImport,
    chart_import: ChartImport,
    viewport: RwSignal<Viewport>,
    cursor_world: RwSignal<Point>,
    canvas_mode: RwSignal<CanvasMode>,
    default_style: RwSignal<ElementStyle>,
    clipboard: RwSignal<Clipboard>,
    modal_open: Signal<bool>,
    shortcuts_open: RwSignal<bool>,
    push_snapshot: Rc<dyn Fn()>,
) {
    let _ = window_event_listener(leptos::ev::paste, move |event: web_sys::Event| {
        if modal_open.get_untracked() || shortcuts_open.get_untracked() {
            return;
        }
        // Do not intercept paste when typing inside an <input>, <textarea>,
        // or contenteditable element.
        if event
            .target()
            .is_some_and(|target| crate::hotkeys::is_text_input(&target))
        {
            return;
        }
        let Ok(data_val) = js_sys::Reflect::get(&event, &"clipboardData".into()) else {
            return;
        };
        let Some(data) = data_val.dyn_ref::<web_sys::DataTransfer>() else {
            return;
        };

        let target_point = {
            let vp = viewport.get_untracked();
            let visible = vp.visible_rect(window_size());
            let cur = cursor_world.get_untracked();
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
            image_import.import_files(img_files, Some(target_point));
            return;
        }

        // 2. Check for text data (Inskea elements payload, tabular charts, or text element)
        if let Ok(text) = data.get_data("text/plain") {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                if let Ok(payload) = serde_json::from_str::<edit_ops::ClipboardPayload>(trimmed) {
                    if payload.inskea_clipboard && !payload.elements.is_empty() {
                        event.prevent_default();
                        edit_ops::paste_elements(
                            doc.scene,
                            payload.elements,
                            &payload.groups,
                            doc.selected_ids,
                            &push_snapshot,
                            target_point,
                        );
                        canvas_mode.set(CanvasMode::Select);
                        doc.show_welcome.set(false);
                        notify::info(doc.notifications, "Pasted elements");
                        return;
                    }
                }

                if chart_import.import_tabular_text(&text, None, Some(target_point)) {
                    event.prevent_default();
                    return;
                }

                // Import pasted SVG markup or Mermaid flowchart directly as editable elements.
                let is_svg = crate::ui::diagram_import::looks_like_svg(trimmed);
                let is_mermaid =
                    crate::ui::diagram_import::parse_mermaid_flowchart(trimmed).is_some();
                if is_svg || is_mermaid {
                    let style = default_style.get_untracked();
                    let mode = if is_svg {
                        crate::ui::diagram_import::DiagramImportMode::Svg
                    } else {
                        crate::ui::diagram_import::DiagramImportMode::Mermaid
                    };
                    if crate::ui::diagram_import::import_diagram_text(
                        &doc,
                        viewport,
                        canvas_mode,
                        &style,
                        &image_import,
                        &push_snapshot,
                        trimmed,
                        mode,
                        Some(target_point),
                    ) {
                        event.prevent_default();
                        return;
                    }
                }

                event.prevent_default();
                let new_id = edit_ops::mutate_scene(doc.scene, &push_snapshot, |s| {
                    edit_ops::paste_text_to_scene(
                        s,
                        &text,
                        target_point,
                        default_style.get_untracked(),
                    )
                });
                if let Some(id) = new_id {
                    doc.selected_ids.set(vec![id]);
                    canvas_mode.set(CanvasMode::Select);
                    doc.show_welcome.set(false);
                    notify::info(doc.notifications, "Pasted text");
                }
                return;
            }
        }

        // 3. Fallback: if clipboardData was empty, check internal clipboard
        let internal_count_before = doc.scene.with_untracked(|s| s.element_count());
        edit_ops::paste_clipboard(
            doc.scene,
            clipboard,
            doc.selected_ids,
            &push_snapshot,
            cursor_world,
        );
        if doc.scene.with_untracked(|s| s.element_count()) > internal_count_before {
            event.prevent_default();
            canvas_mode.set(CanvasMode::Select);
            doc.show_welcome.set(false);
            notify::info(doc.notifications, "Pasted");
        }
    });
}
