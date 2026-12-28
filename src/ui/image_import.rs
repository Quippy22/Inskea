use crate::canvas::{CanvasMode, Viewport};
use crate::document::DocContext;
use crate::edit_ops;
use crate::model::elements::image::Image;
use crate::model::{Element, ElementId, Point};
use crate::tauri_bridge;
use crate::ui::export;
use crate::ui::notify;
use crate::util::window_size;
use leptos::*;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use wasm_bindgen_futures::JsFuture;

/// Accepted by the browser's file input; native dialogs use their own filter.
const BROWSER_ACCEPT: &str =
    "image/png,image/jpeg,image/gif,image/webp,image/svg+xml,image/bmp,image/avif";

/// World-space gap between images imported in the same batch, so a multi-file
/// drop does not stack them all on one spot.
const CASCADE_STEP: f64 = 24.0;

/// Imports image files into the scene, from the file picker or a drop.
///
/// The bytes are embedded as data URLs in the document, so a saved `.skea`
/// file stays self-contained.
#[derive(Clone)]
pub struct ImageImport {
    pub doc: DocContext,
    pub viewport: RwSignal<Viewport>,
    pub canvas_mode: RwSignal<CanvasMode>,
    pub push_snapshot: Rc<dyn Fn()>,
}

impl ImageImport {
    /// Ask the user for one image and import it at the centre of the view.
    pub fn pick(&self) {
        if tauri_bridge::is_tauri() {
            let this = self.clone();
            spawn_local(async move {
                let dir = crate::ui::settings::resolve_default_dir().await;
                let Some(path) = tauri_bridge::pick_image_path(dir.as_deref()).await else {
                    return;
                };
                match tauri_bridge::read_image_data(&path).await {
                    Ok(data_url) => this.place(vec![data_url], None),
                    Err(e) => notify::error(
                        this.doc.notifications,
                        format!("Could not import the image: {e}"),
                    ),
                }
            });
        } else {
            self.browser_pick();
        }
    }

    /// Import images by native path, optionally centred on a world point.
    pub fn import_paths(&self, paths: Vec<String>, at: Option<Point>) {
        let this = self.clone();
        spawn_local(async move {
            let mut data_urls = Vec::new();
            for path in paths {
                match tauri_bridge::read_image_data(&path).await {
                    Ok(data_url) => data_urls.push(data_url),
                    Err(e) => notify::error(
                        this.doc.notifications,
                        format!("Could not import the image: {e}"),
                    ),
                }
            }
            this.place(data_urls, at);
        });
    }

    /// Import browser `File` handles, optionally centred on a world point.
    pub fn import_files(&self, files: Vec<web_sys::File>, at: Option<Point>) {
        let this = self.clone();
        spawn_local(async move {
            let mut data_urls = Vec::new();
            for file in files {
                let mime = file.type_();
                // Some platforms leave the type blank; let `measure` reject
                // anything that cannot actually be decoded.
                if !mime.is_empty() && !mime.starts_with("image/") {
                    notify::error(
                        this.doc.notifications,
                        format!("{} is not an image.", file.name()),
                    );
                    continue;
                }
                if let Some(data_url) = crate::ui::browser_io::read_file_data_url(&file).await {
                    data_urls.push(data_url);
                    continue;
                }
                notify::error(
                    this.doc.notifications,
                    format!("Could not read {}.", file.name()),
                );
            }
            this.place(data_urls, at);
        });
    }

    /// Import pre-encoded image data URLs, optionally centred on a world point.
    pub fn place_data_urls(&self, data_urls: Vec<String>, at: Option<Point>) {
        self.place(data_urls, at);
    }

    /// Measure each data URL, then add the images as one undoable edit.
    fn place(&self, data_urls: Vec<String>, at: Option<Point>) {
        if data_urls.is_empty() {
            return;
        }
        let this = self.clone();
        spawn_local(async move {
            let anchor = at.unwrap_or_else(|| this.view_centre());
            let mut images = Vec::new();
            for (index, data_url) in data_urls.into_iter().enumerate() {
                let Some(((width, height), optimized_src)) = measure_and_optimize(&data_url).await
                else {
                    notify::error(
                        this.doc.notifications,
                        "Could not read that image.".to_string(),
                    );
                    continue;
                };
                let cascade = index as f64 * CASCADE_STEP;
                let centre = Point::new(anchor.x + cascade, anchor.y + cascade);
                images.push(Image::new(optimized_src.into(), width, height, centre));
            }
            if images.is_empty() {
                return;
            }

            let count = images.len();
            let mut ids = Vec::<ElementId>::new();
            edit_ops::mutate_scene(this.doc.scene, &this.push_snapshot, |scene| {
                for image in images {
                    scene.add_element(Element::Image(image));
                    ids.push(scene.next_id - 1);
                }
            });
            this.doc.selected_ids.set(ids);
            this.canvas_mode.set(CanvasMode::Select);
            this.doc.show_welcome.set(false);
            notify::info(
                this.doc.notifications,
                match count {
                    1 => "Imported image.".to_string(),
                    n => format!("Imported {n} images."),
                },
            );
        });
    }

    /// World point at the middle of the visible area.
    fn view_centre(&self) -> Point {
        let visible = self.viewport.get_untracked().visible_rect(window_size());
        Point::new(visible.x + visible.w / 2.0, visible.y + visible.h / 2.0)
    }

    /// Browser fallback for [`pick`]: a hidden file input.
    fn browser_pick(&self) {
        let this = self.clone();
        crate::ui::browser_io::pick_files(BROWSER_ACCEPT, false, move |files| {
            this.import_files(files, None);
        });
    }
}

/// Largest pixel side a freshly imported raster bitmap is allowed before downscaling.
/// Keeping raster dimensions under 2048px preserves crisp 2K quality while avoiding
/// massive memory overhead, base64 string lag, and excessive texture allocations.
const MAX_RASTER_PIXELS: f64 = 2048.0;

/// Measure image dimensions and downscale oversized raster bitmaps to prevent lag.
async fn measure_and_optimize(data_url: &str) -> Option<((f64, f64), String)> {
    let image = web_sys::window()?
        .document()?
        .create_element("img")
        .ok()?
        .dyn_into::<web_sys::HtmlImageElement>()
        .ok()?;
    JsFuture::from(export::image_load_promise(&image, data_url))
        .await
        .ok()?;
    let nw = image.natural_width() as f64;
    let nh = image.natural_height() as f64;
    if !nw.is_finite() || !nh.is_finite() || nw <= 0.0 || nh <= 0.0 {
        return None;
    }
    // Vector SVGs stay untouched as vectors
    if data_url.starts_with("data:image/svg+xml") {
        return Some(((nw, nh), data_url.to_string()));
    }
    // Downscale oversized raster images
    if nw > MAX_RASTER_PIXELS || nh > MAX_RASTER_PIXELS {
        if let Some(downscaled) = downscale_raster(&image, nw, nh, data_url) {
            return Some(((nw, nh), downscaled));
        }
    }
    Some(((nw, nh), data_url.to_string()))
}

fn downscale_raster(
    image: &web_sys::HtmlImageElement,
    nw: f64,
    nh: f64,
    data_url: &str,
) -> Option<String> {
    let scale = (MAX_RASTER_PIXELS / nw.max(nh)).min(1.0);
    let dw = ((nw * scale).round() as u32).max(1);
    let dh = ((nh * scale).round() as u32).max(1);
    let document = web_sys::window()?.document()?;
    let canvas = document
        .create_element("canvas")
        .ok()?
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .ok()?;
    canvas.set_width(dw);
    canvas.set_height(dh);
    let ctx = canvas
        .get_context("2d")
        .ok()??
        .dyn_into::<web_sys::CanvasRenderingContext2d>()
        .ok()?;
    ctx.draw_image_with_html_image_element_and_dw_and_dh(image, 0.0, 0.0, dw as f64, dh as f64)
        .ok()?;
    let mime = if data_url.starts_with("data:image/jpeg") || data_url.starts_with("data:image/jpg")
    {
        "image/jpeg"
    } else if data_url.starts_with("data:image/webp") {
        "image/webp"
    } else {
        "image/png"
    };
    canvas.to_data_url_with_type(mime).ok()
}
