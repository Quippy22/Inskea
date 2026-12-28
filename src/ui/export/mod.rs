mod pdf;
mod raster;
mod svg;
#[cfg(test)]
mod tests;

pub use pdf::{export_all_frames_pdf, export_canvas_pdf_named, export_crop_pdf, export_frame_pdf};
pub(crate) use raster::image_load_promise;
pub use raster::render_scene_thumbnail_data_url;
#[cfg(test)]
pub(crate) use svg::scene_to_thumbnail_svg;
pub use svg::{scene_to_svg, scene_to_svg_crop};

use crate::canvas::settings::Theme;
use crate::canvas::Viewport;
use crate::document::DocContext;
use crate::model::{Element, ElementId, Point, Scene};
use crate::skea;
use crate::tauri_bridge;
use crate::ui::browser_io;
use crate::ui::notify::{self, Notifications};
use leptos::{SignalGetUntracked, SignalWithUntracked};
use wasm_bindgen_futures::spawn_local;

pub(super) fn with_extension(path: String, extension: &str) -> String {
    if path
        .to_ascii_lowercase()
        .ends_with(&format!(".{extension}"))
    {
        path
    } else {
        format!("{path}.{extension}")
    }
}

pub(super) fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Extract a clean document stem from a saved file path, or use `fallback`.
/// E.g. `"/home/user/diagram.skea"` -> `"diagram"`.
pub fn document_stem(saved_path: Option<&str>, fallback: &str) -> String {
    let Some(path) = saved_path else {
        return fallback.to_string();
    };
    let name = file_name(path);
    let stem = name
        .strip_suffix(".skea")
        .or_else(|| name.strip_suffix(".SKEA"))
        .unwrap_or(name);
    if stem.is_empty() {
        fallback.to_string()
    } else {
        stem.to_string()
    }
}

/// Sanitize a frame display name into a clean filename stem (e.g. `"Frame 1"` -> `"frame-1"`).
pub fn frame_filename_stem(raw: &str, fallback_index: u32) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if (ch == ' ' || ch == '-' || ch == '_') && !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        format!("frame-{}", fallback_index.max(1))
    } else {
        out
    }
}

/// Export the current document as a `.skea` file via native save dialog (desktop)
/// or browser download.
pub fn export_skea(doc: &DocContext) {
    let notifications = doc.notifications;
    let content = match doc.scene.with_untracked(skea::save_to_string) {
        Ok(content) => content,
        Err(e) => {
            notify::error(notifications, format!("Could not export the drawing: {e}"));
            return;
        }
    };
    let stem = document_stem(doc.saved_path.get_untracked().as_deref(), "untitled");
    let default_name = format!("{stem}.skea");
    if tauri_bridge::is_tauri() {
        spawn_local(async move {
            let dir = crate::ui::settings::resolve_default_dir().await;
            if let Some(path) = tauri_bridge::pick_save_path(&default_name, dir.as_deref()).await {
                match tauri_bridge::save_skea(&path, &content).await {
                    Ok(()) => {
                        notify::success(notifications, format!("Exported {}", file_name(&path)))
                    }
                    Err(e) => {
                        notify::error(notifications, format!("Could not export the drawing: {e}"))
                    }
                }
            }
        });
    } else if browser_io::download_text(&content, &default_name) {
        notify::success(notifications, format!("Exported {default_name}"));
    } else {
        notify::error(notifications, "Could not export the drawing.");
    }
}

/// Deliver an SVG export to disk (Tauri save dialog) or browser download.
pub fn deliver_svg(svg: String, filename: String, notifications: Notifications) {
    if tauri_bridge::is_tauri() {
        spawn_local(async move {
            let dir = crate::ui::settings::resolve_default_dir().await;
            let Some(path) = tauri_bridge::pick_save_path_svg(&filename, dir.as_deref()).await
            else {
                return;
            };
            let path = with_extension(path, "svg");
            match tauri_bridge::save_file(&path, &svg).await {
                Ok(()) => notify::success(notifications, format!("Exported {}", file_name(&path))),
                Err(e) => notify::error(notifications, format!("Could not export the image: {e}")),
            }
        });
    } else if browser_io::download_text(&svg, &filename) {
        notify::success(notifications, format!("Exported {filename}"));
    } else {
        notify::error(notifications, "Could not export the image.");
    }
}

/// Deliver a CSV export to disk (Tauri save dialog) or browser download.
pub fn deliver_csv(csv: String, filename: String, notifications: Notifications) {
    if tauri_bridge::is_tauri() {
        spawn_local(async move {
            let dir = crate::ui::settings::resolve_default_dir().await;
            let Some(path) = tauri_bridge::pick_save_path_csv(&filename, dir.as_deref()).await
            else {
                return;
            };
            let path = with_extension(path, "csv");
            match tauri_bridge::save_file(&path, &csv).await {
                Ok(()) => notify::success(notifications, format!("Exported {}", file_name(&path))),
                Err(e) => notify::error(notifications, format!("Could not export the CSV: {e}")),
            }
        });
    } else if browser_io::download_text(&csv, &filename) {
        notify::success(notifications, format!("Exported {filename}"));
    } else {
        notify::error(notifications, "Could not export the CSV.");
    }
}

/// Deliver a rasterized PNG export to disk (Tauri save dialog) or browser download.
pub fn deliver_png(svg: String, filename: String, notifications: Notifications) {
    if tauri_bridge::is_tauri() {
        raster::tauri_export_png(svg, filename, notifications);
    } else {
        raster::download_png_from_svg(svg, filename, notifications);
    }
}

/// Build an SVG string cropped to the given selected element IDs, or `None` if nothing is selected.
pub fn selection_svg(
    scene: &Scene,
    viewport: &Viewport,
    screen_size: Point,
    selected: &[ElementId],
    bg: Theme,
) -> Option<String> {
    if selected.is_empty() {
        return None;
    }
    let svg = scene_to_svg(scene, viewport, screen_size, Some(selected), bg);
    if svg.is_empty() {
        None
    } else {
        Some(svg)
    }
}

/// Copy the currently selected elements as raw SVG markup to the system clipboard.
pub fn copy_selection_svg(
    scene: &Scene,
    viewport: &Viewport,
    screen_size: Point,
    selected: &[ElementId],
    bg: Theme,
    notifications: Notifications,
) {
    let Some(svg) = selection_svg(scene, viewport, screen_size, selected, bg) else {
        notify::error(notifications, "Select elements to copy as SVG.");
        return;
    };
    let Some(window) = web_sys::window() else {
        notify::error(notifications, "Clipboard is unavailable.");
        return;
    };
    let promise = window.navigator().clipboard().write_text(&svg);
    spawn_local(async move {
        match wasm_bindgen_futures::JsFuture::from(promise).await {
            Ok(_) => notify::success(notifications, "Copied selection as SVG"),
            Err(_) => notify::error(notifications, "Could not copy SVG to clipboard."),
        }
    });
}

/// Render the currently selected elements to a PNG image and write it to the system clipboard.
pub fn copy_selection_png(
    scene: &Scene,
    viewport: &Viewport,
    screen_size: Point,
    selected: &[ElementId],
    bg: Theme,
    notifications: Notifications,
) {
    let Some(svg) = selection_svg(scene, viewport, screen_size, selected, bg) else {
        notify::error(notifications, "Select elements to copy as PNG.");
        return;
    };
    raster::copy_png_from_svg(svg, notifications);
}

/// Export a single [`Element::Frame`] (and all canvas elements intersecting its bounds)
/// as either a PNG (`as_png = true`) or SVG (`as_png = false`).
pub fn export_frame(
    scene: &Scene,
    frame_id: ElementId,
    as_png: bool,
    bg: Theme,
    notifications: Notifications,
) {
    use crate::model::Bounds;

    let Some((bounds, stem)) = scene
        .with_element(frame_id, |el, _| match el {
            Element::Frame(frame) => Some((
                frame.bounds(),
                frame_filename_stem(&frame.name, frame.frame_order),
            )),
            _ => None,
        })
        .flatten()
    else {
        notify::error(notifications, "Select a frame to export.");
        return;
    };
    let svg = scene_to_svg_crop(scene, bounds, bg);
    if as_png {
        deliver_png(svg, format!("{stem}.png"), notifications);
    } else {
        deliver_svg(svg, format!("{stem}.svg"), notifications);
    }
}
