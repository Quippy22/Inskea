use super::svg::scene_to_thumbnail_svg;
use super::{file_name, with_extension};
use crate::canvas::settings::Theme;
use crate::model::Scene;
use crate::ui::browser_io;
use crate::ui::notify::{self, Notifications};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

/// Create a JS Promise that resolves when the image finishes loading.
pub(crate) fn image_load_promise(img: &web_sys::HtmlImageElement, url: &str) -> js_sys::Promise {
    let img2 = img.clone();
    let img3 = img.clone();
    let url2 = String::from(url);
    js_sys::Promise::new(
        &mut move |resolve: js_sys::Function, reject: js_sys::Function| {
            let onload_cb = Closure::once_into_js(move || {
                let _ = resolve.call0(&JsValue::null());
            });
            let onerror_cb = Closure::once_into_js(move || {
                let _ = reject.call0(&JsValue::null());
            });
            img2.set_onload(Some(onload_cb.unchecked_ref()));
            img3.set_onerror(Some(onerror_cb.unchecked_ref()));
            img2.set_src(&url2);
        },
    )
}

/// Create a JS Promise that resolves with the blob from `canvas.toBlob()`.
fn canvas_to_blob_promise(canvas: &web_sys::HtmlCanvasElement) -> js_sys::Promise {
    let c = canvas.clone();
    js_sys::Promise::new(
        &mut move |resolve: js_sys::Function, _reject: js_sys::Function| {
            let resolve_err = resolve.clone();
            let cb = Closure::once_into_js(move |blob: Option<web_sys::Blob>| {
                let val = match blob {
                    Some(b) => JsValue::from(b),
                    None => JsValue::null(),
                };
                let _ = resolve.call1(&JsValue::null(), &val);
            });
            if c.to_blob(cb.unchecked_ref()).is_err() {
                let _ = resolve_err.call1(&JsValue::null(), &JsValue::null());
            }
        },
    )
}

fn svg_blob(svg: &str) -> Option<web_sys::Blob> {
    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(svg));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type("image/svg+xml");
    web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts).ok()
}

thread_local! {
    static CACHED_FONT_CSS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Embed the app font in the SVG used for rasterization on desktop.
async fn svg_with_fonts(svg: String) -> String {
    if !crate::tauri_bridge::is_tauri() {
        return svg;
    }
    if let Some(css) = CACHED_FONT_CSS.with(|c| c.borrow().clone()) {
        return inject_styles(svg, &css);
    }
    let Ok(fonts) = crate::tauri_bridge::get_font_data().await else {
        return svg;
    };
    let css = font_face_css(&fonts);
    if css.is_empty() {
        // Fonts may still be installing in the background on desktop; retry on the next call.
        return svg;
    }
    CACHED_FONT_CSS.with(|c| *c.borrow_mut() = Some(css.clone()));
    inject_styles(svg, &css)
}

pub(super) fn font_face_css(fonts: &[String]) -> String {
    let family = crate::model::elements::text::FONT_FAMILY;
    let mut css = String::new();
    for (i, data) in fonts.iter().enumerate() {
        let style = if i == 0 { "normal" } else { "italic" };
        css.push_str(&format!(
            "@font-face {{ font-family: \"{family}\"; \
             src: url(\"data:font/ttf;base64,{data}\") format(\"truetype\"); \
             font-weight: 100 900; font-style: {style}; }}"
        ));
    }
    css
}

/// Insert a `<style>` block after the opening `<svg>` tag.
pub(super) fn inject_styles(svg: String, css: &str) -> String {
    match svg.find('>') {
        Some(pos) => {
            let (open, rest) = svg.split_at(pos + 1);
            format!("{open}<style>{css}</style>{rest}")
        }
        None => svg,
    }
}

/// Shared SVG→`<img>`→`<canvas>` rasterizer used by PNG exports and Main Menu thumbnails.
async fn svg_to_canvas(svg: &str) -> Option<web_sys::HtmlCanvasElement> {
    let svg = svg_with_fonts(svg.to_string()).await;
    let document = web_sys::window()?.document()?;
    let blob = svg_blob(&svg)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).ok()?;
    let img = document
        .create_element("img")
        .ok()?
        .dyn_into::<web_sys::HtmlImageElement>()
        .ok()?;
    if wasm_bindgen_futures::JsFuture::from(image_load_promise(&img, &url))
        .await
        .is_err()
    {
        web_sys::Url::revoke_object_url(&url).ok();
        return None;
    }
    let canvas = document
        .create_element("canvas")
        .ok()?
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .ok()?;
    let (w, h) = (img.natural_width(), img.natural_height());
    canvas.set_width(w.max(1));
    canvas.set_height(h.max(1));
    let ctx = canvas
        .get_context("2d")
        .ok()
        .flatten()?
        .dyn_into::<web_sys::CanvasRenderingContext2d>()
        .ok()?;
    let _ = ctx.draw_image_with_html_image_element(&img, 0.0, 0.0);
    web_sys::Url::revoke_object_url(&url).ok();
    Some(canvas)
}

async fn svg_to_png_blob(svg: &str) -> Option<web_sys::Blob> {
    let canvas = svg_to_canvas(svg).await?;
    wasm_bindgen_futures::JsFuture::from(canvas_to_blob_promise(&canvas))
        .await
        .ok()
        .and_then(|v| v.dyn_into::<web_sys::Blob>().ok())
}

/// Render a reduced-resolution PNG data URL for a board preview card using the
/// standard SVG→canvas export pipeline. Returns `None` for empty scenes.
pub async fn render_scene_thumbnail_data_url(
    scene: &Scene,
    bg: Theme,
    max_w: u32,
    max_h: u32,
) -> Option<String> {
    let svg = scene_to_thumbnail_svg(scene, bg, max_w, max_h)?;
    let canvas = svg_to_canvas(&svg).await?;
    canvas.to_data_url_with_type("image/png").ok()
}

pub(super) fn download_png_from_svg(svg: String, filename: String, notifications: Notifications) {
    spawn_local(async move {
        let Some(blob) = svg_to_png_blob(&svg).await else {
            notify::error(notifications, "Could not render the PNG export.");
            return;
        };
        if browser_io::download_blob(&blob, &filename) {
            notify::success(notifications, format!("Exported {filename}"));
        } else {
            notify::error(notifications, "Could not render the PNG export.");
        }
    });
}

/// Rasterize `svg` to a PNG `Blob` and write it to the system clipboard using
/// `navigator.clipboard.write([new ClipboardItem({ "image/png": blob })])`.
pub(super) fn copy_png_from_svg(svg: String, notifications: Notifications) {
    spawn_local(async move {
        let Some(blob) = svg_to_png_blob(&svg).await else {
            notify::error(notifications, "Could not render the PNG image.");
            return;
        };
        let Some(window) = web_sys::window() else {
            notify::error(notifications, "Clipboard is unavailable.");
            return;
        };
        let Ok(ctor_val) = js_sys::Reflect::get(&window, &JsValue::from_str("ClipboardItem"))
        else {
            notify::error(notifications, "Image clipboard is not supported here.");
            return;
        };
        let Ok(ctor) = ctor_val.dyn_into::<js_sys::Function>() else {
            notify::error(notifications, "Image clipboard is not supported here.");
            return;
        };
        let payload = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&payload, &JsValue::from_str("image/png"), &blob);
        let args = js_sys::Array::of1(&payload);
        let Ok(item) = js_sys::Reflect::construct(&ctor, &args) else {
            notify::error(notifications, "Could not create clipboard image.");
            return;
        };
        let clipboard = window.navigator().clipboard();
        let Ok(write_fn) = js_sys::Reflect::get(&clipboard, &JsValue::from_str("write"))
            .and_then(|v| v.dyn_into::<js_sys::Function>())
        else {
            notify::error(notifications, "Image clipboard is not supported here.");
            return;
        };
        let items = js_sys::Array::of1(&item);
        match write_fn.call1(&clipboard, &items) {
            Ok(val) => match val.dyn_into::<js_sys::Promise>() {
                Ok(promise) => match wasm_bindgen_futures::JsFuture::from(promise).await {
                    Ok(_) => notify::success(notifications, "Copied selection as PNG"),
                    Err(_) => notify::error(notifications, "Could not copy PNG to clipboard."),
                },
                Err(_) => notify::success(notifications, "Copied selection as PNG"),
            },
            Err(_) => notify::error(notifications, "Could not copy PNG to clipboard."),
        }
    });
}

pub(super) fn tauri_export_png(svg: String, default_name: String, notifications: Notifications) {
    spawn_local(async move {
        let Some(blob) = svg_to_png_blob(&svg).await else {
            notify::error(notifications, "Could not render the PNG export.");
            return;
        };
        let dir = crate::ui::settings::resolve_default_dir().await;
        let Some(path) =
            crate::tauri_bridge::pick_save_path_png(&default_name, dir.as_deref()).await
        else {
            return;
        };
        let path = with_extension(path, "png");
        let Some(bytes) = browser_io::blob_to_bytes(&blob).await else {
            notify::error(notifications, "Could not render the PNG export.");
            return;
        };
        match crate::tauri_bridge::save_file_binary(&path, &bytes).await {
            Ok(()) => notify::success(notifications, format!("Exported {}", file_name(&path))),
            Err(e) => notify::error(notifications, format!("Could not export the image: {e}")),
        }
    });
}
