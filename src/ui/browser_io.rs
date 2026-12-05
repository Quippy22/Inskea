//! Shared browser DOM file picking, reading, and download helpers.
//!
//! Uses `Closure::once_into_js` so one-shot DOM callbacks are reclaimed by the
//! JS engine instead of leaking WASM closures.

use leptos::set_timeout;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

struct ActiveFilePicker {
    input: web_sys::HtmlInputElement,
    on_pick: Option<Box<dyn FnOnce(Vec<web_sys::File>)>>,
    on_change: Option<Closure<dyn FnMut()>>,
    on_cancel: Option<Closure<dyn FnMut()>>,
    on_focus: Option<Closure<dyn FnMut()>>,
}

thread_local! {
    static ACTIVE_PICKER: RefCell<Option<Rc<RefCell<ActiveFilePicker>>>> = const { RefCell::new(None) };
}

impl ActiveFilePicker {
    fn collect_files(input: &web_sys::HtmlInputElement) -> Vec<web_sys::File> {
        input
            .files()
            .map(|list| (0..list.length()).filter_map(|i| list.item(i)).collect())
            .unwrap_or_default()
    }

    fn finish(state: &Rc<RefCell<Self>>, files: Vec<web_sys::File>) {
        let on_pick = {
            let mut s = state.borrow_mut();
            let Some(cb) = s.on_pick.take() else {
                return;
            };
            s.input.set_onchange(None);
            if let Some(cancel) = s.on_cancel.as_ref() {
                let _ = s
                    .input
                    .remove_event_listener_with_callback("cancel", cancel.as_ref().unchecked_ref());
            }
            if let Some(focus) = s.on_focus.as_ref() {
                if let Some(win) = web_sys::window() {
                    let _ = win.remove_event_listener_with_callback(
                        "focus",
                        focus.as_ref().unchecked_ref(),
                    );
                }
            }
            s.input.remove();
            cb
        };

        ACTIVE_PICKER.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().is_some_and(|cur| Rc::ptr_eq(cur, state)) {
                *slot = None;
            }
        });

        // Defer dropping the Closure handles until the currently executing JS
        // callback has returned cleanly.
        let state_for_drop = Rc::clone(state);
        set_timeout(
            move || {
                let mut s = state_for_drop.borrow_mut();
                s.on_change = None;
                s.on_cancel = None;
                s.on_focus = None;
            },
            Duration::ZERO,
        );

        on_pick(files);
    }
}

/// Open a hidden `<input type="file">` picker and invoke `on_pick` with the
/// selected files (empty if canceled).
pub fn pick_files(
    accept: &str,
    multiple: bool,
    on_pick: impl FnOnce(Vec<web_sys::File>) + 'static,
) {
    // Clean up any stale picker that never finished (e.g. a dialog closed without firing events).
    if let Some(prev) = ACTIVE_PICKER.with(|slot| slot.borrow_mut().take()) {
        ActiveFilePicker::finish(&prev, Vec::new());
    }

    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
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

    let state = Rc::new(RefCell::new(ActiveFilePicker {
        input: input_el.clone(),
        on_pick: Some(Box::new(on_pick)),
        on_change: None,
        on_cancel: None,
        on_focus: None,
    }));

    let on_change = {
        let state = Rc::clone(&state);
        let input_for_change = input_el.clone();
        Closure::<dyn FnMut()>::new(move || {
            let files = ActiveFilePicker::collect_files(&input_for_change);
            ActiveFilePicker::finish(&state, files);
        })
    };

    let on_cancel = {
        let state = Rc::clone(&state);
        Closure::<dyn FnMut()>::new(move || {
            ActiveFilePicker::finish(&state, Vec::new());
        })
    };

    // Fallback for browsers that do not emit the `cancel` event on `<input type="file">`:
    // once the OS dialog closes, the window regains focus. Wait briefly for `change` to fire
    // before treating the dialog as canceled and cleaning up.
    let on_focus = {
        let state = Rc::clone(&state);
        let input_for_focus = input_el.clone();
        Closure::<dyn FnMut()>::new(move || {
            let state = Rc::clone(&state);
            let input_for_timeout = input_for_focus.clone();
            set_timeout(
                move || {
                    if state.borrow().on_pick.is_some() {
                        let files = ActiveFilePicker::collect_files(&input_for_timeout);
                        ActiveFilePicker::finish(&state, files);
                    }
                },
                Duration::from_millis(300),
            );
        })
    };

    input_el.set_onchange(Some(on_change.as_ref().unchecked_ref()));
    let _ = input_el.add_event_listener_with_callback("cancel", on_cancel.as_ref().unchecked_ref());
    let _ = window.add_event_listener_with_callback("focus", on_focus.as_ref().unchecked_ref());

    {
        let mut s = state.borrow_mut();
        s.on_change = Some(on_change);
        s.on_cancel = Some(on_cancel);
        s.on_focus = Some(on_focus);
    }
    ACTIVE_PICKER.with(|slot| *slot.borrow_mut() = Some(state));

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
pub fn download_text(content: &str, filename: &str) -> bool {
    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(content));
    match web_sys::Blob::new_with_str_sequence(&parts) {
        Ok(blob) => download_blob(&blob, filename),
        Err(_) => false,
    }
}

/// Trigger a browser download for raw bytes with the given MIME type.
pub fn download_bytes(bytes: &[u8], filename: &str, mime: &str) -> bool {
    let parts = js_sys::Array::new();
    let uint8 = js_sys::Uint8Array::from(bytes);
    parts.push(&uint8);
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    match web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts) {
        Ok(blob) => download_blob(&blob, filename),
        Err(_) => false,
    }
}
