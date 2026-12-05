use super::{file_name, frame_filename_stem, with_extension};
use crate::canvas::settings::Theme;
use crate::canvas::{combined_bounds, Viewport};
use crate::model::{Element, ElementId, Point, Rect, Scene};
use crate::ui::browser_io;
use crate::ui::notify::{self, Notifications};
use wasm_bindgen_futures::spawn_local;

/// Deliver a PDF byte buffer to disk (Tauri save dialog) or browser download.
fn deliver_pdf(
    bytes: Vec<u8>,
    filename: String,
    browser_toast: String,
    notifications: Notifications,
) {
    let filename = with_extension(filename, "pdf");
    if crate::tauri_bridge::is_tauri() {
        spawn_local(async move {
            let dir = crate::ui::settings::resolve_default_dir().await;
            let Some(path) =
                crate::tauri_bridge::pick_save_path_pdf(&filename, dir.as_deref()).await
            else {
                return;
            };
            let path = with_extension(path, "pdf");
            match crate::tauri_bridge::save_file_binary(&path, &bytes).await {
                Ok(()) => notify::info(notifications, format!("Exported {}", file_name(&path))),
                Err(e) => notify::error(notifications, format!("Could not export the PDF: {e}")),
            }
        });
    } else if browser_io::download_bytes(&bytes, &filename, "application/pdf") {
        notify::info(notifications, browser_toast);
    } else {
        notify::error(notifications, "Could not export the PDF.");
    }
}

/// Export all frames in document sequence as a multi-page PDF document.
pub fn export_all_frames_pdf(scene: &Scene, bg: Theme, notifications: Notifications) {
    use crate::model::elements::Bounds;

    let frames = scene.frames_ordered();
    if frames.is_empty() {
        notify::error(notifications, "No frames in the document to export.");
        return;
    }

    let mut pages = Vec::with_capacity(frames.len());
    for frame in &frames {
        let bounds = frame.bounds();
        let elements = scene.elements_in_view(bounds);
        pages.push(crate::pdf::render_scene_to_pdf_page(&elements, bounds, bg));
    }

    let pdf_bytes = crate::pdf::build_pdf(&pages, "Frames Gallery");
    let filename = "frames-gallery.pdf".to_string();
    let toast = format!("Exported {} frames to {filename}", pages.len());
    deliver_pdf(pdf_bytes, filename, toast, notifications);
}

/// Export a single frame as a 1-page PDF document.
pub fn export_frame_pdf(
    scene: &Scene,
    frame_id: ElementId,
    bg: Theme,
    notifications: Notifications,
) {
    use crate::model::elements::Bounds;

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
    let elements = scene.elements_in_view(bounds);
    let page = crate::pdf::render_scene_to_pdf_page(&elements, bounds, bg);
    let filename = format!("{stem}.pdf");
    let pdf_bytes = crate::pdf::build_pdf(&[page], &stem);
    let toast = format!("Exported {filename}");
    deliver_pdf(pdf_bytes, filename, toast, notifications);
}

/// Export the canvas or selection as a PDF document with a custom filename.
pub fn export_canvas_pdf_named(
    scene: &Scene,
    viewport: &Viewport,
    screen: Point,
    selected: Option<&[ElementId]>,
    bg: Theme,
    default_name: String,
    notifications: Notifications,
) {
    let (view, elements, filename): (Rect, Vec<Element>, String) = match selected {
        Some(ids) if !ids.is_empty() => {
            let elements: Vec<_> = ids
                .iter()
                .filter_map(|id| scene.element_by_id(*id))
                .collect();
            if let Some(b) = combined_bounds(ids, &elements) {
                let pad = 10.0;
                let crop = Rect::new(b.x - pad, b.y - pad, b.w + pad * 2.0, b.h + pad * 2.0);
                (crop, elements, default_name)
            } else {
                notify::error(notifications, "Nothing to export.");
                return;
            }
        }
        _ => {
            let view = viewport.visible_rect(screen);
            let elements = scene.elements_in_view(view);
            (view, elements, default_name)
        }
    };

    let page = crate::pdf::render_scene_to_pdf_page(&elements, view, bg);
    let title = if filename.contains("selection") {
        "Inskea Selection"
    } else {
        "Inskea Canvas"
    };
    let pdf_bytes = crate::pdf::build_pdf(&[page], title);
    let filename = with_extension(filename, "pdf");
    let toast = format!("Exported {filename}");
    deliver_pdf(pdf_bytes, filename, toast, notifications);
}

/// Export a cropped area of the canvas as a PDF document.
pub fn export_crop_pdf(
    scene: &Scene,
    crop: Rect,
    bg: Theme,
    default_name: String,
    notifications: Notifications,
) {
    let elements = scene.elements_in_view(crop);
    let page = crate::pdf::render_scene_to_pdf_page(&elements, crop, bg);
    let pdf_bytes = crate::pdf::build_pdf(&[page], &default_name);
    let filename = with_extension(default_name, "pdf");
    let toast = format!("Exported {filename}");
    deliver_pdf(pdf_bytes, filename, toast, notifications);
}
