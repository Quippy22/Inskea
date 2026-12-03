//! Shared browser DOM file picking, reading, and download helpers.
//!
//! Uses `Closure::once_into_js` so one-shot DOM callbacks are reclaimed by the
//! JS engine instead of leaking WASM closures.

use leptos::set_timeout;
use std::time::Duration;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Open a hidden `<input type="file">` picker and invoke `on_pick` with the
/// selected files (empty if canceled).
pub fn pick_files(
    accept: &str,
    multiple: bool,
    on_pick: impl FnOnce(Vec<web_sys::File>) + 'static,
) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let Ok(input) = document.create_element("input") else {
        return;
    };
    let _ = input.set_attribute("type", "file");
    let _ = input.set_attribute("accept", accept);
    let _ = input.set_attribute("style", "display:none");
    if multiple {
        let _ = input.set_attribute("multiple", "");
    }
    let Some(body) = document.body() else {
        return;
    };
    let _ = body.append_child(&input);

    let Ok(input_el) = input.clone().dyn_into::<web_sys::HtmlInputElement>() else {
        input.remove();
        return;
    };
    let input_for_change = input_el.clone();
    let on_change = Closure::once_into_js(move || {
        let files: Vec<web_sys::File> = input_for_change
            .files()
            .map(|list| (0..list.length()).filter_map(|i| list.item(i)).collect())
            .unwrap_or_default();
        input_for_change.remove();
        on_pick(files);
    });
    input_el.set_onchange(Some(on_change.unchecked_ref()));
    input_el.click();
}

/// Open a hidden `<input type="file">` picker for a single file.
pub fn pick_file(accept: &str, on_pick: impl FnOnce(web_sys::File) + 'static) {
    pick_files(accept, false, move |mut files| {
        if let Some(file) = files.drain(..).next() {
            on_pick(file);
        }
    });
}

/// Read a browser [`web_sys::File`] as UTF-8 text.
pub async fn read_file_text(file: &web_sys::File) -> Result<String, ()> {
    let value = JsFuture::from(file.text()).await.map_err(|_| ())?;
    value.as_string().ok_or(())
}

/// Read a browser [`web_sys::File`] as a `data:` URL.
pub async fn read_file_data_url(file: &web_sys::File) -> Option<String> {
    let reader = web_sys::FileReader::new().ok()?;
    let reader_for_promise = reader.clone();
    let promise = js_sys::Promise::new(&mut move |resolve, reject| {
        let reader_on_load = reader_for_promise.clone();
        let on_load = Closure::once_into_js(move || {
            let result = reader_on_load.result().unwrap_or(JsValue::NULL);
            let _ = resolve.call1(&JsValue::NULL, &result);
        });
        let on_error = Closure::once_into_js(move || {
            let _ = reject.call1(&JsValue::NULL, &JsValue::NULL);
        });
        reader_for_promise.set_onload(Some(on_load.unchecked_ref()));
        reader_for_promise.set_onerror(Some(on_error.unchecked_ref()));
    });
    reader.read_as_data_url(file).ok()?;
    JsFuture::from(promise).await.ok()?.as_string()
}

/// Read the raw bytes of a [`web_sys::Blob`] via `Blob.arrayBuffer()`.
pub async fn blob_to_bytes(blob: &web_sys::Blob) -> Option<Vec<u8>> {
    let buf = JsFuture::from(blob.array_buffer()).await.ok()?;
    if buf.is_null() || buf.is_undefined() {
        return None;
    }
    Some(js_sys::Uint8Array::new(&buf).to_vec())
}

/// Trigger a browser download for a [`web_sys::Blob`] and revoke its object URL after 1s.
pub fn download_blob(blob: &web_sys::Blob, filename: &str) -> bool {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return false;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(blob) else {
        return false;
    };
    let Ok(anchor) = document.create_element("a") else {
        let _ = web_sys::Url::revoke_object_url(&url);
        return false;
    };
    let _ = anchor.set_attribute("href", &url);
    let _ = anchor.set_attribute("download", filename);
    let _ = anchor.set_attribute("style", "display:none");
    if let Some(body) = document.body() {
        let _ = body.append_child(&anchor);
        let _ = anchor
            .dyn_ref::<web_sys::HtmlElement>()
            .map(|el| el.click());
        let _ = body.remove_child(&anchor);
    }
    // Revoke after a beat: some browsers read the URL lazily.
    set_timeout(
        move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        },
        Duration::from_secs(1),
    );
    true
}

/// Trigger a browser download for a UTF-8 text string.
pub fn download_text(content: &str, filename: &str) {
    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(content));
    if let Ok(blob) = web_sys::Blob::new_with_str_sequence(&parts) {
        download_blob(&blob, filename);
    }
}

/// Trigger a browser download for raw bytes with the given MIME type.
pub fn download_bytes(bytes: &[u8], filename: &str, mime: &str) {
    let parts = js_sys::Array::new();
    let uint8 = js_sys::Uint8Array::from(bytes);
    parts.push(&uint8);
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    if let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts) {
        download_blob(&blob, filename);
    }
}
