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

#[cfg(any(target_arch = "wasm32", test))]
fn decode_hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Percent-decode `%XX` byte sequences per RFC 2397 (`data:` URLs).
/// Literal `+` and malformed/incomplete `%` sequences (such as `width="100%"`
/// in unencoded inline SVGs) are preserved verbatim.
#[cfg(any(target_arch = "wasm32", test))]
fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (
                decode_hex_nibble(bytes[i + 1]),
                decode_hex_nibble(bytes[i + 2]),
            ) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

#[cfg(any(target_arch = "wasm32", test))]
fn normalize_data_url_mime<'a>(header: &'a str, default_mime: &'static str) -> &'a str {
    let trimmed = header.trim();
    if trimmed.is_empty() {
        return default_mime;
    }
    let mut parts = trimmed.split(';');
    let media_type = parts.next().unwrap_or("").trim();
    if media_type.is_empty() {
        return default_mime;
    }
    // Strip non-standard bare parameters like `;utf8` so `BlobPropertyBag`
    // doesn't reject the MIME type, while keeping standard `key=value` params.
    if parts.all(|param| param.contains('=')) {
        trimmed
    } else {
        media_type
    }
}

/// Decode a `data:` URL into its MIME type and raw payload bytes, handling both
/// `;base64,` and percent-encoded non-base64 payloads.
#[cfg(any(target_arch = "wasm32", test))]
fn decode_data_url(data_url: &str) -> Option<(&str, Vec<u8>)> {
    use base64::Engine;

    let payload = data_url.strip_prefix("data:")?;
    let (meta, body) = payload.split_once(',')?;
    if meta.len() >= 7 && meta[meta.len() - 7..].eq_ignore_ascii_case(";base64") {
        let header = &meta[..meta.len() - 7];
        let mime = normalize_data_url_mime(header, "application/octet-stream");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(body.trim())
            .ok()?;
        Some((mime, bytes))
    } else {
        let mime = normalize_data_url_mime(meta, "text/plain;charset=US-ASCII");
        Some((mime, percent_decode_bytes(body)))
    }
}

#[cfg(target_arch = "wasm32")]
fn data_url_to_blob_url(data_url: &str) -> Option<String> {
    let (mime, bytes) = decode_data_url(data_url)?;
    let uint8 = js_sys::Uint8Array::from(bytes.as_slice());
    let parts = js_sys::Array::new();
    parts.push(&uint8);
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).ok()?;
    web_sys::Url::create_object_url_with_blob(&blob).ok()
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

    #[test]
    fn decode_data_url_percent_decodes_non_base64_payloads() {
        let svg_url = "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%3E%E2%9C%93%3c%2fsvg%3e";
        let (mime, bytes) = decode_data_url(svg_url).expect("should decode percent-encoded SVG");
        assert_eq!(mime, "image/svg+xml");
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "<svg xmlns=\"http://www.w3.org/2000/svg\">✓</svg>"
        );

        // Bare `;utf8` parameter is normalized and literal `%` / `+` are preserved.
        let unencoded = r#"data:image/svg+xml;utf8,<svg width="100%">a+b%</svg>"#;
        let (mime, bytes) = decode_data_url(unencoded).expect("should decode inline SVG");
        assert_eq!(mime, "image/svg+xml");
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            r#"<svg width="100%">a+b%</svg>"#
        );

        // Standard charset parameter is preserved.
        let with_charset = "data:image/svg+xml;charset=utf-8,%3Csvg%2F%3E";
        let (mime, bytes) = decode_data_url(with_charset).unwrap();
        assert_eq!(mime, "image/svg+xml;charset=utf-8");
        assert_eq!(bytes, b"<svg/>");

        // Empty MIME defaults to RFC 2397 text/plain.
        let (mime, bytes) = decode_data_url("data:,hello%20world").unwrap();
        assert_eq!(mime, "text/plain;charset=US-ASCII");
        assert_eq!(bytes, b"hello world");

        // Base64 payloads continue to decode normally.
        let (mime, bytes) = decode_data_url("data:image/svg+xml;base64,PHN2Zy8+").unwrap();
        assert_eq!(mime, "image/svg+xml");
        assert_eq!(bytes, b"<svg/>");

        assert!(decode_data_url("data:no-comma").is_none());
        assert!(decode_data_url("https://example.com/img.png").is_none());
    }
}
