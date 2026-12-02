use crate::model::elements::utils::{resize_box, rotate_bbox};
use crate::model::resize::ResizeContext;
use crate::model::*;
use leptos::IntoView;
use std::rc::Rc;

/// Largest world-space side a freshly imported image is scaled down to.
/// Smaller images keep their natural size.
pub const MAX_IMPORT_SIZE: f64 = 512.0;

/// A raster or vector image referenced by a data URL.
///
/// The image bytes live in the document itself (base64-encoded in `src`), so a
/// `.skea` file is self-contained and does not depend on the original file
/// staying on disk. The URL is shared through an [`Rc`] so undo snapshots and
/// scene clones do not copy the encoded bytes.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Image {
    /// Position, size, rotation, and opacity.
    pub data: ElementData,
    /// Full data URL (`data:image/png;base64,...`) used as the SVG `href`.
    pub src: Rc<str>,
}

impl Image {
    /// Create an image centred on `center`, scaled down to fit
    /// [`MAX_IMPORT_SIZE`] while preserving its aspect ratio.
    pub fn new(src: Rc<str>, natural_width: f64, natural_height: f64, center: Point) -> Self {
        let (width, height) = fit_size(natural_width, natural_height);
        let mut data = ElementData::new(0);
        data.world_point = Point::new(center.x - width / 2.0, center.y - height / 2.0);
        data.width = width;
        data.height = height;
        #[cfg(target_arch = "wasm32")]
        let _ = display_href(&src);
        Self { data, src }
    }
}

/// Fit an image's natural size into [`MAX_IMPORT_SIZE`] without enlarging it.
/// Invalid or missing intrinsic dimensions fall back to a square.
fn fit_size(natural_width: f64, natural_height: f64) -> (f64, f64) {
    let valid = |v: f64| v.is_finite() && v > 0.0;
    if !valid(natural_width) || !valid(natural_height) {
        return (MAX_IMPORT_SIZE, MAX_IMPORT_SIZE);
    }
    let scale = (MAX_IMPORT_SIZE / natural_width.max(natural_height)).min(1.0);
    (
        (natural_width * scale).max(1.0),
        (natural_height * scale).max(1.0),
    )
}

#[cfg(target_arch = "wasm32")]
use std::rc::Weak;

#[cfg(target_arch = "wasm32")]
struct BlobCacheEntry {
    src: Weak<str>,
    url: String,
}

#[cfg(target_arch = "wasm32")]
fn hash_image_src(s: &str) -> u64 {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ (len as u64);
    let mix = |h: &mut u64, slice: &[u8]| {
        for &b in slice {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    if len <= 1024 {
        mix(&mut h, bytes);
    } else {
        // Sample 64 evenly-spaced 16-byte windows across the full payload
        // (including header, middle image data, and tail) so PNG headers/IEND
        // trailers cannot cause collisions while staying O(1) on huge images.
        let step = (len - 16) / 63;
        for i in 0..64 {
            let start = (i * step).min(len - 16);
            mix(&mut h, &bytes[start..start + 16]);
        }
    }
    h
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    /// Content-addressed `blob:` URL cache keyed by `(len, content_hash)`.
    /// Stores `Weak<str>` handles so dropped images cannot cause pointer-reuse
    /// aliasing and dead `blob:` URLs are revoked automatically.
    static BLOB_CACHE: std::cell::RefCell<std::collections::HashMap<(usize, u64), Vec<BlobCacheEntry>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

#[cfg(target_arch = "wasm32")]
fn prune_dead_entries(cache: &mut std::collections::HashMap<(usize, u64), Vec<BlobCacheEntry>>) {
    cache.retain(|_, entries| {
        entries.retain(|entry| {
            if entry.src.strong_count() > 0 {
                true
            } else {
                let _ = web_sys::Url::revoke_object_url(&entry.url);
                false
            }
        });
        !entries.is_empty()
    });
}

/// Retrieve a short, browser-cached `blob:` URL for a `data:` URL on wasm32,
/// avoiding huge string allocations and re-decoding overhead during canvas rendering.
pub(crate) fn display_href(src: &Rc<str>) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        if src.starts_with("data:") {
            let key = (src.len(), hash_image_src(src));
            let cached = BLOB_CACHE.with(|cache| {
                let mut map = cache.borrow_mut();
                let entries = map.get_mut(&key)?;
                let mut found = None;
                entries.retain(|entry| {
                    let Some(live) = entry.src.upgrade() else {
                        let _ = web_sys::Url::revoke_object_url(&entry.url);
                        return false;
                    };
                    if found.is_none() && (Rc::ptr_eq(&live, src) || live.as_ref() == src.as_ref())
                    {
                        found = Some(entry.url.clone());
                    }
                    true
                });
                if entries.is_empty() {
                    map.remove(&key);
                }
                found
            });
            if let Some(url) = cached {
                return url;
            }
            if let Some(url) = data_url_to_blob_url(src) {
                BLOB_CACHE.with(|cache| {
                    let mut map = cache.borrow_mut();
                    if map.len() > 64 {
                        prune_dead_entries(&mut map);
                    }
                    map.entry(key).or_default().push(BlobCacheEntry {
                        src: Rc::downgrade(src),
                        url: url.clone(),
                    });
                });
                return url;
            }
        }
    }
    src.to_string()
}

#[cfg(target_arch = "wasm32")]
fn data_url_to_blob_url(data_url: &str) -> Option<String> {
    use base64::Engine;

    let payload = data_url.strip_prefix("data:")?;
    if let Some((header, b64_part)) = payload.split_once(";base64,") {
        let mime = if header.is_empty() {
            "application/octet-stream"
        } else {
            header
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64_part.trim())
            .ok()?;
        let uint8 = js_sys::Uint8Array::from(bytes.as_slice());
        let parts = js_sys::Array::new();
        parts.push(&uint8);
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type(mime);
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).ok()?;
        web_sys::Url::create_object_url_with_blob(&blob).ok()
    } else if let Some((mime, text_part)) = payload.split_once(',') {
        let parts = js_sys::Array::new();
        parts.push(&wasm_bindgen::JsValue::from_str(text_part));
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type(mime);
        let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts).ok()?;
        web_sys::Url::create_object_url_with_blob(&blob).ok()
    } else {
        None
    }
}

impl Render for Image {
    fn render(&self, _zoom: f64) -> leptos::View {
        let x = self.data.world_point.x;
        let y = self.data.world_point.y;
        let w = self.data.width;
        let h = self.data.height;
        let href = display_href(&self.src);
        let opacity = self.data.style.opacity;
        let inner = leptos::view! {
            <image
                x=x
                y=y
                width=w
                height=h
                href=href
                preserveAspectRatio="none"
                opacity=opacity
                decoding="async"
                style="image-rendering: auto; will-change: transform;"
            />
        }
        .into_view();
        if self.data.rotation == 0.0 {
            inner
        } else {
            let cx = x + w / 2.0;
            let cy = y + h / 2.0;
            let deg = self.data.rotation.to_degrees();
            leptos::view! { <g transform=format!("rotate({} {} {})", deg, cx, cy)>{inner}</g> }
                .into_view()
        }
    }
}

impl HitTest for Image {
    fn hit_test(&self, point: Point, margin: f64) -> bool {
        self.data.hit_test_box(point, margin)
    }
}

impl Bounds for Image {
    fn bounds(&self) -> Rect {
        self.data.bounds()
    }
}

impl Offset for Image {
    fn offset(&mut self, dx: f64, dy: f64) {
        self.data.world_point.offset(dx, dy);
    }
}

impl Rotate for Image {
    fn rotate_around(&mut self, point: Point, delta: f64) {
        rotate_bbox(&mut self.data, point, delta);
    }
}

impl Resize for Image {
    fn resize(&mut self, ctx: &ResizeContext) {
        resize_box(&mut self.data, ctx);
    }
}

impl UpdateDrag for Image {
    fn update_drag(&mut self, _current: Point, _anchor: Point, _shift: bool, _zoom: f64) {
        // Images are imported, not dragged to size.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_fits_large_images_and_keeps_small_ones() {
        assert_eq!(fit_size(2048.0, 1024.0), (512.0, 256.0));
        assert_eq!(fit_size(100.0, 50.0), (100.0, 50.0));
        assert_eq!(fit_size(0.0, 0.0), (MAX_IMPORT_SIZE, MAX_IMPORT_SIZE));
    }

    #[test]
    fn new_image_is_centred_and_keeps_the_aspect_ratio() {
        let image = Image::new(
            "data:image/png;base64,AA".into(),
            200.0,
            100.0,
            Point::new(50.0, 60.0),
        );
        assert_eq!(image.data.width, 200.0);
        assert_eq!(image.data.height, 100.0);
        assert_eq!(image.data.world_point, Point::new(-50.0, 10.0));
    }

    #[test]
    fn hit_test_follows_the_rotation() {
        let mut image = Image::new(
            "data:image/png;base64,AA".into(),
            100.0,
            100.0,
            Point::new(50.0, 50.0),
        );
        assert_eq!(image.data.world_point, Point::new(0.0, 0.0));
        image.data.rotation = std::f64::consts::FRAC_PI_2;
        // Inside the rotated image, not outside it.
        assert!(image.hit_test(Point::new(50.0, 10.0), 0.0));
        assert!(!image.hit_test(Point::new(-40.0, 50.0), 0.0));
    }

    #[test]
    fn resize_reuses_the_box_handles() {
        let mut image = Image::new(
            "data:image/png;base64,AA".into(),
            100.0,
            50.0,
            Point::new(50.0, 25.0),
        );
        let orig = Element::Image(image.clone());
        image.resize(&ResizeContext {
            orig: &orig,
            handle: crate::model::resize::ResizeHandle::Se,
            pointer_world: Point::new(200.0, 100.0),
            start_world: Point::new(100.0, 50.0),
            shift: false,
            alt: false,
            multi: false,
            bx: 0.0,
            by: 0.0,
            bw: 100.0,
            bh: 50.0,
        });
        assert_eq!((image.data.width, image.data.height), (200.0, 100.0));
    }
}
