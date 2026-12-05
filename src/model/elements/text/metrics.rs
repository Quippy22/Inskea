/// Measure rendered text width (world units) at `font_size`.
///
/// Under wasm this measures against `canvas 2d` with the real font, which
/// matches the SVG rendering. Natively (unit tests) there is no DOM, so a
/// deterministic per-char heuristic is used instead.
pub(crate) fn measure_text_width(text: &str, font_size: f64, font_family: &str) -> f64 {
    cached_metrics(text, font_size, font_family).width
}

/// Tight glyph metrics (world units) of `text` at `font_size`: rendered width,
/// glyph ascent above the baseline, and glyph descent below it.
///
/// Under wasm the actual bounding box reported by `canvas 2d` matches the SVG
/// rendering exactly, so the selection box hugs the true glyphs instead of a
/// hard-coded fraction of the font size (which drifts off for fonts whose
/// ascender/descender differ from the guess). Natively a heuristic is used.
pub(crate) fn measure_text_extent(
    text: &str,
    font_size: f64,
    font_family: &str,
) -> (f64, f64, f64) {
    let metrics = cached_metrics(text, font_size, font_family);
    (metrics.width, metrics.ascent, metrics.descent)
}

/// Glyph measurements for a single run of text.
#[derive(Clone, Copy, Debug)]
pub(super) struct GlyphMetrics {
    width: f64,
    ascent: f64,
    descent: f64,
}

/// Keeps repeated layout and bounds passes from crossing into `canvas 2d` for
/// the same words over and over (text bounds are recomputed on every edit and
/// the selection outline measures each line). Bounded per bucket and across
/// distinct `(family, font_size)` buckets so corner-resizing or large documents
/// cannot grow the cache without limit.
const METRICS_CACHE_LIMIT: usize = 8192;
pub(super) const METRICS_BUCKET_LIMIT: usize = 64;

thread_local! {
    /// Family name to a small integer, so a cache hit never has to clone the
    /// family name just to build a key.
    static FONT_FAMILIES: std::cell::RefCell<std::collections::HashMap<Box<str>, u16>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// `(family, font size)` to the measurements of every run seen at that size.
    /// The inner map is keyed by `Box<str>` but looked up by `&str`, so the
    /// common case allocates nothing.
    static METRICS_CACHE: std::cell::RefCell<MetricsCache> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// `(family, font size bits)` to the runs measured at that size.
type MetricsCache =
    std::collections::HashMap<(u16, u64), std::collections::HashMap<Box<str>, GlyphMetrics>>;

/// Drop every cached measurement. A webfont that finishes loading after the
/// first paint invalidates all earlier values, which were measured against the
/// fallback face.
pub(crate) fn invalidate_metrics_cache() {
    METRICS_CACHE.with(|cache| cache.borrow_mut().clear());
}

fn family_id(font_family: &str) -> u16 {
    FONT_FAMILIES.with(|families| {
        let mut families = families.borrow_mut();
        if let Some(id) = families.get(font_family) {
            return *id;
        }
        let id = families.len() as u16 + 1;
        families.insert(font_family.into(), id);
        id
    })
}

#[cfg(test)]
pub(super) fn metrics_cache_bucket_count() -> usize {
    METRICS_CACHE.with(|cache| cache.borrow().len())
}

pub(super) fn cached_metrics(text: &str, font_size: f64, font_family: &str) -> GlyphMetrics {
    let family = family_id(font_family);
    let key = (family, font_size.to_bits());
    METRICS_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(by_size) = cache.get(&key) {
            if let Some(metrics) = by_size.get(text) {
                return *metrics;
            }
        }
        let metrics = measure_uncached(text, font_size, font_family);
        if !cache.contains_key(&key) && cache.len() >= METRICS_BUCKET_LIMIT {
            cache.clear();
        }
        let by_size = cache.entry(key).or_default();
        if by_size.len() >= METRICS_CACHE_LIMIT {
            by_size.clear();
        }
        by_size.insert(text.into(), metrics);
        metrics
    })
}

pub(super) fn measure_uncached(text: &str, font_size: f64, font_family: &str) -> GlyphMetrics {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(ctx) = canvas_context() {
            ctx.set_font(&format!("{font_size}px {font_family}, sans-serif"));
            if let Ok(metrics) = ctx.measure_text(text) {
                return GlyphMetrics {
                    width: metrics.width(),
                    ascent: metrics.actual_bounding_box_ascent(),
                    descent: metrics.actual_bounding_box_descent(),
                };
            }
        }
    }
    let _ = font_family;
    GlyphMetrics {
        width: text.chars().count() as f64 * font_size * 0.55,
        ascent: font_size * 0.85,
        descent: font_size * 0.25,
    }
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    /// Scratch 2D context reused for every glyph measurement. Creating a
    /// fresh `<canvas>` per measurement allocated a DOM element on every
    /// text render and hit test.
    static MEASURE_CTX: std::cell::OnceCell<web_sys::CanvasRenderingContext2d> =
        const { std::cell::OnceCell::new() };
}

#[cfg(target_arch = "wasm32")]
fn canvas_context() -> Option<web_sys::CanvasRenderingContext2d> {
    use wasm_bindgen::JsCast;
    MEASURE_CTX.with(|cell| {
        cell.get()
            .or_else(|| {
                let document = web_sys::window()?.document()?;
                let canvas = document.create_element("canvas").ok()?;
                let ctx = canvas
                    .dyn_into::<web_sys::HtmlCanvasElement>()
                    .ok()?
                    .get_context("2d")
                    .ok()??
                    .dyn_into::<web_sys::CanvasRenderingContext2d>()
                    .ok()?;
                cell.set(ctx).ok()?;
                cell.get()
            })
            .cloned()
    })
}
