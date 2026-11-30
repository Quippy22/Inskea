use crate::canvas::settings::Theme;
use crate::canvas::{combined_bounds, Viewport};
use crate::model::{Element, ElementId, Point, Rect, Scene};
use crate::ui::notify::{self, Notifications};
use leptos::set_timeout;
use std::time::Duration;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

fn with_extension(path: String, extension: &str) -> String {
    if path
        .to_ascii_lowercase()
        .ends_with(&format!(".{extension}"))
    {
        path
    } else {
        format!("{path}.{extension}")
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Extract a clean document stem from a saved file path, or use `fallback`.
/// E.g. `"/home/user/diagram.skea"` -> `"diagram"`.
pub fn document_stem(saved_path: Option<&str>, fallback: &str) -> String {
    let Some(path) = saved_path else {
        return fallback.to_string();
    };
    let name = file_name(path);
    let stem = if let Some(stripped) = name.strip_suffix(".skea") {
        stripped
    } else if let Some(stripped) = name.strip_suffix(".SKEA") {
        stripped
    } else {
        name
    };
    if stem.is_empty() {
        fallback.to_string()
    } else {
        stem.to_string()
    }
}

// ── Browser download helpers ──────────────────────────────────────────

pub fn download_string(content: &str, filename: &str) {
    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(content));
    let blob = web_sys::Blob::new_with_str_sequence(&parts).expect("failed to create Blob");
    let url = web_sys::Url::create_object_url_with_blob(&blob).expect("failed to create URL");
    let document = web_sys::window().unwrap().document().unwrap();
    let anchor = document.create_element("a").unwrap();
    anchor.set_attribute("href", &url).ok();
    anchor.set_attribute("download", filename).ok();
    anchor.set_attribute("style", "display:none").ok();
    document.body().unwrap().append_child(&anchor).ok();
    let _ = anchor
        .dyn_ref::<web_sys::HtmlElement>()
        .map(|el| el.click());
    document.body().unwrap().remove_child(&anchor).ok();
    // Revoke after a beat: some browsers read the URL lazily.
    set_timeout(
        move || {
            web_sys::Url::revoke_object_url(&url).ok();
        },
        Duration::from_secs(1),
    );
}

pub fn download_bytes(bytes: &[u8], filename: &str, mime: &str) {
    let parts = js_sys::Array::new();
    let uint8 = js_sys::Uint8Array::from(bytes);
    parts.push(&uint8);
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts)
        .expect("failed to create Blob");
    let url = web_sys::Url::create_object_url_with_blob(&blob).expect("failed to create URL");
    let document = web_sys::window().unwrap().document().unwrap();
    let anchor = document.create_element("a").unwrap();
    anchor.set_attribute("href", &url).ok();
    anchor.set_attribute("download", filename).ok();
    anchor.set_attribute("style", "display:none").ok();
    document.body().unwrap().append_child(&anchor).ok();
    let _ = anchor
        .dyn_ref::<web_sys::HtmlElement>()
        .map(|el| el.click());
    document.body().unwrap().remove_child(&anchor).ok();
    set_timeout(
        move || {
            web_sys::Url::revoke_object_url(&url).ok();
        },
        Duration::from_secs(1),
    );
}

/// SVG export: walks elements and builds a minimal SVG string.
/// When `selected` is `Some` and non-empty, only matching elements are
/// included and the viewBox is set to the tight bounds of the selection.
pub fn scene_to_svg(
    scene: &Scene,
    viewport: &Viewport,
    screen: Point,
    selected: Option<&[ElementId]>,
    bg: Theme,
) -> String {
    let (view, width, height, elements): (Rect, f64, f64, Vec<Element>) = match selected {
        Some(ids) if !ids.is_empty() => {
            let elements: Vec<_> = ids
                .iter()
                .filter_map(|id| scene.element_by_id(*id))
                .collect();
            let bounds = combined_bounds(ids, &elements);
            if let Some(b) = bounds {
                let pad = 10.0;
                (
                    Rect::new(b.x - pad, b.y - pad, b.w + pad * 2.0, b.h + pad * 2.0),
                    b.w + pad * 2.0,
                    b.h + pad * 2.0,
                    elements,
                )
            } else {
                return String::new();
            }
        }
        _ => {
            let view = viewport.visible_rect(screen);
            (view, screen.x, screen.y, scene.elements_in_view(view))
        }
    };
    let element_body = svg_body(&elements, selected);
    svg_document(view, width, height, bg, &element_body)
}

pub fn scene_to_svg_crop(scene: &Scene, crop: Rect, bg: Theme) -> String {
    let element_body = svg_body(&scene.elements_in_view(crop), None);
    svg_document(crop, crop.w, crop.h, bg, &element_body)
}

/// Choose the world-space crop rectangle for a board card preview.
///
/// If the board defines a frame named `Preview`, `Thumbnail`, or `Cover`
/// (case-insensitive), that frame is used directly; otherwise all elements on
/// the board are framed with a small margin.
pub fn preview_crop_rect(scene: &Scene) -> Option<Rect> {
    use crate::model::elements::Bounds;

    if let Some(cover) = scene.frames_ordered().into_iter().find(|f| {
        let name = f.name.trim().to_ascii_lowercase();
        matches!(name.as_str(), "preview" | "thumbnail" | "cover")
    }) {
        let b = cover.bounds();
        if b.w > 0.0 && b.h > 0.0 {
            return Some(b);
        }
    }

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for el in scene.elements() {
        let b = el.bounds();
        min_x = min_x.min(b.x);
        min_y = min_y.min(b.y);
        max_x = max_x.max(b.x + b.w);
        max_y = max_y.max(b.y + b.h);
    }

    if !min_x.is_finite() {
        return None;
    }

    let pad = 16.0;
    let w = (max_x - min_x).max(1.0) + pad * 2.0;
    let h = (max_y - min_y).max(1.0) + pad * 2.0;
    Some(Rect::new(min_x - pad, min_y - pad, w, h))
}

/// Expand `crop` centered so it matches `target_aspect` (`width / height`),
/// preventing mismatched letterbox bars inside fixed-aspect card previews.
fn frame_crop_to_aspect(crop: Rect, target_aspect: f64) -> Rect {
    let cw = crop.w.max(1.0);
    let ch = crop.h.max(1.0);
    let current_aspect = cw / ch;
    if current_aspect < target_aspect {
        let framed_w = ch * target_aspect;
        Rect::new(crop.x - (framed_w - cw) * 0.5, crop.y, framed_w, ch)
    } else if current_aspect > target_aspect {
        let framed_h = cw / target_aspect;
        Rect::new(crop.x, crop.y - (framed_h - ch) * 0.5, cw, framed_h)
    } else {
        crop
    }
}

/// Render a board preview SVG framed to the `max_w x max_h` aspect ratio
/// so the export rasterizer produces a crisp low-resolution card thumbnail.
pub fn scene_to_thumbnail_svg(scene: &Scene, bg: Theme, max_w: u32, max_h: u32) -> Option<String> {
    let crop = preview_crop_rect(scene)?;
    let out_w = (max_w.max(1)) as f64;
    let out_h = (max_h.max(1)) as f64;
    let framed = frame_crop_to_aspect(crop, out_w / out_h);
    let element_body = svg_body(&scene.elements_in_view(crop), None);
    Some(svg_document(framed, out_w, out_h, bg, &element_body))
}

/// The on-screen canvas background. Exports paint it too: the default drawing
/// colour is white, which would be invisible on a viewer's white backdrop if
/// the image were transparent.
fn bg_color(bg: Theme) -> &'static str {
    bg.canvas()
}

/// `width`/`height` give the SVG an intrinsic pixel size. Without them an SVG
/// loaded into an `<img>` falls back to a default 300×150 raster for PNG
/// export, regardless of the drawing's size.
fn svg_document(view: Rect, width: f64, height: f64, bg: Theme, body: &str) -> String {
    let (x, y, w, h) = (view.x, view.y, view.w, view.h);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{width}" height="{height}" viewBox="{x} {y} {w} {h}"><rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{}"/>{body}</svg>"#,
        bg_color(bg)
    )
}

/// Escape text content for XML. Attribute values in this exporter are numeric
/// or palette-derived, so only text content needs this.
fn escape_xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn svg_body(elements: &[Element], selected: Option<&[ElementId]>) -> String {
    let mut out = String::new();
    for el in elements {
        if selected.is_none_or(|ids| ids.contains(&el.id())) {
            out.push_str(&el_svg(el));
        }
    }
    out
}

fn el_svg(el: &Element) -> String {
    use std::fmt::Write;
    let body = match el {
        Element::Rectangle(r) => {
            let fill = r
                .data
                .style
                .fill_color
                .as_ref()
                .map(|c| c.to_hex())
                .unwrap_or_else(|| "none".to_string());
            let (rx, ry) = match r.data.style.edge_style {
                crate::model::elements::EdgeStyle::Rounded => {
                    (r.data.style.roundness, r.data.style.roundness)
                }
                crate::model::elements::EdgeStyle::Sharp => (0.0, 0.0),
            };
            let rect = format!(
                r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" ry="{}" fill="{}" stroke="{}" stroke-width="{}" stroke-dasharray="{}" stroke-linejoin="{}" opacity="{}"/>"#,
                r.data.world_point.x,
                r.data.world_point.y,
                r.data.width,
                r.data.height,
                rx,
                ry,
                fill,
                r.data.style.stroke_color.to_hex(),
                r.data.style.stroke_width,
                r.data.style.stroke_style.stroke_dasharray(),
                r.data.style.edge_style.stroke_linejoin(),
                r.data.style.opacity,
            );
            if r.data.rotation == 0.0 {
                rect
            } else {
                let cx = r.data.world_point.x + r.data.width / 2.0;
                let cy = r.data.world_point.y + r.data.height / 2.0;
                let deg = r.data.rotation.to_degrees();
                format!(r#"<g transform="rotate({deg} {cx} {cy})">{rect}</g>"#)
            }
        }
        Element::Ellipse(e) => {
            let fill = e
                .data
                .style
                .fill_color
                .as_ref()
                .map(|c| c.to_hex())
                .unwrap_or_else(|| "none".to_string());
            let cx = e.data.world_point.x + e.data.width / 2.0;
            let cy = e.data.world_point.y + e.data.height / 2.0;
            let ellipse = format!(
                r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" fill="{}" stroke="{}" stroke-width="{}" stroke-dasharray="{}" stroke-linejoin="{}" opacity="{}"/>"#,
                cx,
                cy,
                e.data.width / 2.0,
                e.data.height / 2.0,
                fill,
                e.data.style.stroke_color.to_hex(),
                e.data.style.stroke_width,
                e.data.style.stroke_style.stroke_dasharray(),
                e.data.style.edge_style.stroke_linejoin(),
                e.data.style.opacity,
            );
            if e.data.rotation == 0.0 {
                ellipse
            } else {
                let deg = e.data.rotation.to_degrees();
                format!(r#"<g transform="rotate({deg} {cx} {cy})">{ellipse}</g>"#)
            }
        }
        Element::Line(l) => {
            let d = crate::model::elements::path::path_d(&l.points, l.line_style.curve_mode);
            let opacity = l.data.style.opacity;
            let linejoin = l.data.style.edge_style.stroke_linejoin();
            let linecap = match l.data.style.edge_style {
                crate::model::elements::EdgeStyle::Sharp => "butt",
                crate::model::elements::EdgeStyle::Rounded => "round",
            };
            let dash = l.data.style.stroke_style.stroke_dasharray();
            // Same stroke attributes as the on-screen render, including the
            // arrowheads (which inherit them from their group there).
            let attrs = format!(
                r#"stroke-linecap="{linecap}" stroke-linejoin="{linejoin}" stroke-dasharray="{dash}""#
            );
            let mut out = format!(
                r#"<path d="{}" fill="none" stroke="{}" stroke-width="{}" {attrs} opacity="{}"/>"#,
                d,
                l.data.style.stroke_color.to_hex(),
                l.data.style.stroke_width,
                opacity,
            );
            if l.points.len() >= 2 {
                let sw = l.data.style.stroke_width;
                if l.line_style.has_start_arrowhead {
                    let pts = crate::model::elements::utils::arrowhead_polyline(
                        &l.points[1],
                        &l.points[0],
                        sw,
                    );
                    if !pts.is_empty() {
                        let _ = write!(
                            out,
                            r#"<polyline points="{}" fill="none" stroke="{}" stroke-width="{}" {attrs} opacity="{}"/>"#,
                            pts,
                            l.data.style.stroke_color.to_hex(),
                            sw,
                            opacity,
                        );
                    }
                }
                if l.line_style.has_end_arrowhead {
                    let pts = crate::model::elements::utils::arrowhead_polyline(
                        &l.points[l.points.len() - 2],
                        &l.points[l.points.len() - 1],
                        sw,
                    );
                    if !pts.is_empty() {
                        let _ = write!(
                            out,
                            r#"<polyline points="{}" fill="none" stroke="{}" stroke-width="{}" {attrs} opacity="{}"/>"#,
                            pts,
                            l.data.style.stroke_color.to_hex(),
                            sw,
                            opacity,
                        );
                    }
                }
            }
            out
        }
        Element::Connector(c) => {
            let opacity = c.data.style.opacity;
            let linejoin = c.data.style.edge_style.stroke_linejoin();
            let linecap = match c.data.style.edge_style {
                crate::model::elements::EdgeStyle::Sharp => "butt",
                crate::model::elements::EdgeStyle::Rounded => "round",
            };
            let dash = c.data.style.stroke_style.stroke_dasharray();
            let attrs = format!(
                r#"stroke-linecap="{linecap}" stroke-linejoin="{linejoin}" stroke-dasharray="{dash}""#
            );
            let mut out = format!(
                r#"<path d="{}" fill="none" stroke="{}" stroke-width="{}" {attrs} opacity="{}"/>"#,
                c.path_d(),
                c.data.style.stroke_color.to_hex(),
                c.data.style.stroke_width,
                opacity,
            );
            let sw = c.data.style.stroke_width;
            let (start_arrow, end_arrow) = c.arrowheads(sw);
            for pts in [start_arrow, end_arrow].into_iter().flatten() {
                if !pts.is_empty() {
                    let _ = write!(
                        out,
                        r#"<polyline points="{}" fill="none" stroke="{}" stroke-width="{}" {attrs} opacity="{}"/>"#,
                        pts,
                        c.data.style.stroke_color.to_hex(),
                        sw,
                        opacity,
                    );
                }
            }
            out
        }
        Element::Text(t) => {
            let anchor = t.align.anchor();
            let anchor_x = match t.align {
                crate::model::TextAlign::Left => t.data.world_point.x,
                crate::model::TextAlign::Center => t.data.world_point.x + t.data.width / 2.0,
                crate::model::TextAlign::Right => t.data.world_point.x + t.data.width,
            };
            // Clamp exactly like the on-screen render, so the exported text
            // sits on the same baseline at the same size.
            let fs = t
                .data
                .style
                .font_size
                .max(crate::model::elements::text::MIN_FONT_SIZE);
            let mut out = format!(
                r#"<text x="{}" y="{}" text-anchor="{}" font-size="{}" font-family="{}" fill="{}" opacity="{}">"#,
                anchor_x,
                t.data.world_point.y + fs * crate::model::elements::text::TEXT_ASCENT_RATIO,
                anchor,
                fs,
                crate::model::elements::text::FONT_STACK,
                t.data.style.stroke_color.to_hex(),
                t.data.style.opacity,
            );
            for (i, line) in t.wrapped.lines.iter().enumerate() {
                let esc = escape_xml_text(line);
                let dy = if i == 0 { 0.0 } else { fs * 1.2 };
                let _ = write!(
                    out,
                    r#"<tspan x="{}" dy="{}">{}</tspan>"#,
                    anchor_x, dy, esc
                );
            }
            out.push_str("</text>");
            if t.data.rotation == 0.0 {
                out
            } else {
                let cx = t.data.world_point.x + t.data.width / 2.0;
                let cy = t.data.world_point.y + t.data.height / 2.0;
                let deg = t.data.rotation.to_degrees();
                format!(r#"<g transform="rotate({deg} {cx} {cy})">{out}</g>"#)
            }
        }
        Element::Freehand(f) => {
            // Reuse the on-screen smoothing so the exported stroke has the
            // same shape, and mirror the stroke attributes exactly.
            let d = crate::model::elements::freehand::build_smooth_path(&f.points);
            let linejoin = f.data.style.edge_style.stroke_linejoin();
            let linecap = match f.data.style.edge_style {
                crate::model::elements::EdgeStyle::Sharp => "butt",
                crate::model::elements::EdgeStyle::Rounded => "round",
            };
            format!(
                r#"<path d="{}" fill="none" stroke="{}" stroke-width="{}" stroke-linecap="{}" stroke-linejoin="{}" stroke-dasharray="{}" opacity="{}"/>"#,
                d,
                f.data.style.stroke_color.to_hex(),
                f.data.style.stroke_width,
                linecap,
                linejoin,
                f.data.style.stroke_style.stroke_dasharray(),
                f.data.style.opacity,
            )
        }
        Element::Image(i) => {
            // The data URL is embedded in the document, so exports stay
            // self-contained and work when loaded as an <img> for PNG.
            let image = format!(
                r#"<image x="{}" y="{}" width="{}" height="{}" href="{}" xlink:href="{}" preserveAspectRatio="none" opacity="{}"/>"#,
                i.data.world_point.x,
                i.data.world_point.y,
                i.data.width,
                i.data.height,
                i.src,
                i.src,
                i.data.style.opacity,
            );
            if i.data.rotation == 0.0 {
                image
            } else {
                let cx = i.data.world_point.x + i.data.width / 2.0;
                let cy = i.data.world_point.y + i.data.height / 2.0;
                let deg = i.data.rotation.to_degrees();
                format!(r#"<g transform="rotate({deg} {cx} {cy})">{image}</g>"#)
            }
        }
        Element::Chart(c) => {
            let sg = c.scene_graph();
            let opacity = c.data.style.opacity;
            let mut inner = String::new();
            if let Some(r) = sg.card {
                let _ = write!(
                    inner,
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" ry="{}" fill="{}" fill-opacity="{}" stroke="{}" stroke-width="{}" stroke-dasharray="{}"/>"#,
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    r.rx,
                    r.rx,
                    r.fill,
                    r.fill_opacity,
                    r.stroke,
                    r.stroke_width,
                    r.stroke_dasharray,
                );
            }
            for l in sg.lines {
                let _ = write!(
                    inner,
                    r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{}" stroke-width="{}" stroke-dasharray="{}" opacity="{}"/>"#,
                    l.x1, l.y1, l.x2, l.y2, l.stroke, l.stroke_width, l.stroke_dasharray, l.opacity,
                );
            }
            for r in sg.rects {
                let _ = write!(
                    inner,
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" ry="{}" fill="{}" fill-opacity="{}" stroke="{}" stroke-width="{}" stroke-dasharray="{}"/>"#,
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    r.rx,
                    r.rx,
                    r.fill,
                    r.fill_opacity,
                    r.stroke,
                    r.stroke_width,
                    r.stroke_dasharray,
                );
            }
            for p in sg.paths {
                let _ = write!(
                    inner,
                    r#"<path d="{}" fill="{}" fill-opacity="{}" stroke="{}" stroke-width="{}" stroke-dasharray="{}" stroke-linecap="{}" stroke-linejoin="{}"/>"#,
                    p.d,
                    p.fill,
                    p.fill_opacity,
                    p.stroke,
                    p.stroke_width,
                    p.stroke_dasharray,
                    p.linecap,
                    p.linejoin,
                );
            }
            for ci in sg.circles {
                let _ = write!(
                    inner,
                    r#"<circle cx="{}" cy="{}" r="{}" fill="{}" stroke="{}" stroke-width="{}"/>"#,
                    ci.cx, ci.cy, ci.r, ci.fill, ci.stroke, ci.stroke_width,
                );
            }
            for t in sg.texts {
                let weight = if t.bold { "600" } else { "400" };
                let _ = write!(
                    inner,
                    r#"<text x="{}" y="{}" text-anchor="{}" font-size="{}" font-family="{}" font-weight="{}" fill="{}" opacity="{}">{}</text>"#,
                    t.x,
                    t.y,
                    t.anchor,
                    t.font_size,
                    crate::model::elements::text::FONT_STACK,
                    weight,
                    t.fill,
                    t.opacity,
                    escape_xml_text(&t.text),
                );
            }
            let out = format!(r#"<g opacity="{opacity}">{inner}</g>"#);
            if c.data.rotation == 0.0 {
                out
            } else {
                let cx = c.data.world_point.x + c.data.width / 2.0;
                let cy = c.data.world_point.y + c.data.height / 2.0;
                let deg = c.data.rotation.to_degrees();
                format!(r#"<g transform="rotate({deg} {cx} {cy})">{out}</g>"#)
            }
        }
        Element::Frame(f) => {
            let fill = f
                .data
                .style
                .fill_color
                .as_ref()
                .map(|c| c.to_hex())
                .unwrap_or_else(|| "none".to_string());
            let rect = format!(
                r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{}" stroke="{}" stroke-width="1.5" stroke-linejoin="miter" opacity="{}"/>"#,
                f.data.world_point.x,
                f.data.world_point.y,
                f.data.width,
                f.data.height,
                fill,
                f.data.style.stroke_color.to_hex(),
                f.data.style.opacity,
            );
            if f.data.rotation == 0.0 {
                rect
            } else {
                let cx = f.data.world_point.x + f.data.width / 2.0;
                let cy = f.data.world_point.y + f.data.height / 2.0;
                let deg = f.data.rotation.to_degrees();
                format!(r#"<g transform="rotate({deg} {cx} {cy})">{rect}</g>"#)
            }
        }
    };
    let Some(label) = el.data().embedded_text.as_ref() else {
        return body;
    };
    if label.wrapped.raw.is_empty() {
        return body;
    }
    let Some(layout) = crate::model::elements::embedded_text::layout_for_element(el) else {
        return body;
    };
    let mut text = format!(
        r#"<text x="{}" y="{}" text-anchor="middle" font-size="{}" font-family="{}" fill="{}" opacity="{}">"#,
        layout.center.x,
        layout.center.y - layout.height / 2.0
            + layout.font_size * crate::model::elements::text::TEXT_ASCENT_RATIO,
        layout.font_size,
        crate::model::elements::text::FONT_STACK,
        label.color.to_hex(),
        el.data().style.opacity,
    );
    for (index, line) in layout.lines.iter().enumerate() {
        let dy = if index == 0 { "0" } else { "1.2em" };
        let _ = write!(
            text,
            r#"<tspan x="{}" dy="{}">{}</tspan>"#,
            layout.center.x,
            dy,
            escape_xml_text(line),
        );
    }
    text.push_str("</text>");
    let text = if layout.rotation == 0.0 {
        text
    } else {
        let deg = layout.rotation.to_degrees();
        let cx = layout.center.x;
        let cy = layout.center.y;
        format!(r#"<g transform="rotate({deg} {cx} {cy})">{text}</g>"#)
    };
    if let Some(bounds) = layout.path_bounds {
        let id = crate::model::elements::embedded_text::mask_id(el.data());
        let margin = 16.0;
        let (x, y) = (bounds.x - margin, bounds.y - margin);
        let (width, height) = (bounds.w + margin * 2.0, bounds.h + margin * 2.0);
        let mask_x = layout.center.x - layout.mask_width / 2.0;
        let mask_y = layout.center.y - layout.height / 2.0;
        let mask_height = layout.height + layout.font_size * 0.35;
        format!(
            r#"<defs><mask id="{id}" maskUnits="userSpaceOnUse" x="{x}" y="{y}" width="{width}" height="{height}"><rect x="{x}" y="{y}" width="{width}" height="{height}" fill="white"/><rect x="{mask_x}" y="{mask_y}" width="{}" height="{mask_height}" fill="black"/></mask></defs><g mask="url(#{id})">{body}</g>{text}"#,
            layout.mask_width,
        )
    } else {
        format!("{body}{text}")
    }
}

/// Create a JS Promise that resolves when the image finishes loading.
pub(crate) fn image_load_promise(img: &web_sys::HtmlImageElement, url: &str) -> js_sys::Promise {
    let img2 = img.clone();
    let img3 = img.clone();
    let url2 = String::from(url);
    js_sys::Promise::new(
        &mut move |resolve: js_sys::Function, reject: js_sys::Function| {
            let onload_cb = wasm_bindgen::closure::Closure::once(move || {
                let _ = resolve.call0(&JsValue::null());
            });
            let onerror_cb = wasm_bindgen::closure::Closure::once(move || {
                let _ = reject.call0(&JsValue::null());
            });
            img2.set_onload(Some(onload_cb.as_ref().unchecked_ref()));
            onload_cb.forget();
            img3.set_onerror(Some(onerror_cb.as_ref().unchecked_ref()));
            onerror_cb.forget();
            img2.set_src(&url2);
        },
    )
}

/// Create a JS Promise that resolves with the blob from canvas.to_blob().
/// Resolves with `null` when the canvas cannot be encoded, so callers get an
/// error instead of awaiting forever.
fn canvas_to_blob_promise(canvas: &web_sys::HtmlCanvasElement) -> js_sys::Promise {
    let c = canvas.clone();
    js_sys::Promise::new(
        &mut move |resolve: js_sys::Function, _reject: js_sys::Function| {
            let resolve_err = resolve.clone();
            let cb = wasm_bindgen::closure::Closure::once(move |blob: Option<web_sys::Blob>| {
                let val = match blob {
                    Some(b) => JsValue::from(b),
                    None => JsValue::null(),
                };
                let _ = resolve.call1(&JsValue::null(), &val);
            });
            if c.to_blob(cb.as_ref().unchecked_ref()).is_err() {
                let _ = resolve_err.call1(&JsValue::null(), &JsValue::null());
            }
            cb.forget();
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

/// Embed the app font in the SVG used for rasterization. An SVG loaded into
/// an `<img>` cannot use `@font-face` rules from the surrounding document, so
/// native PNG export would otherwise fall back to a different font. Browsers
/// already share their installed fonts with the image, so they are untouched.
async fn svg_with_fonts(svg: String) -> String {
    if !crate::tauri_bridge::is_tauri() {
        return svg;
    }
    if let Some(css) = CACHED_FONT_CSS.with(|c| c.borrow().clone()) {
        return if css.is_empty() {
            svg
        } else {
            inject_styles(svg, &css)
        };
    }
    let Ok(fonts) = crate::tauri_bridge::get_font_data().await else {
        return svg;
    };
    let css = font_face_css(&fonts);
    CACHED_FONT_CSS.with(|c| *c.borrow_mut() = Some(css.clone()));
    if css.is_empty() {
        return svg;
    }
    inject_styles(svg, &css)
}

fn font_face_css(fonts: &[String]) -> String {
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
fn inject_styles(svg: String, css: &str) -> String {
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

/// Shared SVG→canvas→blob pipeline used by both browser and Tauri PNG export.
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

pub fn download_png_from_svg(svg: String, filename: String, notifications: Notifications) {
    spawn_local(async move {
        let Some(blob) = svg_to_png_blob(&svg).await else {
            notify::error(notifications, "Could not render the PNG export.");
            return;
        };
        let Some(document) = web_sys::window().and_then(|window| window.document()) else {
            return;
        };
        let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
            notify::error(notifications, "Could not render the PNG export.");
            return;
        };
        let Ok(anchor) = document.create_element("a") else {
            return;
        };
        anchor.set_attribute("href", &url).ok();
        anchor.set_attribute("download", &filename).ok();
        anchor.set_attribute("style", "display:none").ok();
        if let Some(body) = document.body() {
            body.append_child(&anchor).ok();
            let _ = anchor
                .dyn_ref::<web_sys::HtmlElement>()
                .map(|element| element.click());
            body.remove_child(&anchor).ok();
        }
        // Revoke after a beat: some browsers read the URL lazily.
        set_timeout(
            move || {
                web_sys::Url::revoke_object_url(&url).ok();
            },
            Duration::from_secs(1),
        );
    });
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

    let Some(Element::Frame(frame)) = scene.element_by_id(frame_id) else {
        notify::error(notifications, "Select a frame to export.");
        return;
    };
    let bounds = frame.bounds();
    let stem = frame_filename_stem(&frame.name, frame.frame_order);
    let svg = scene_to_svg_crop(scene, bounds, bg);
    let tauri = crate::tauri_bridge::is_tauri();
    if as_png {
        let filename = format!("{stem}.png");
        if tauri {
            tauri_export_png_named(svg, filename, notifications);
        } else {
            download_png_from_svg(svg, filename, notifications);
        }
    } else {
        let filename = format!("{stem}.svg");
        if tauri {
            tauri_export_svg_named(svg, filename, notifications);
        } else {
            download_string(&svg, &filename);
        }
    }
}

/// Tauri-native SVG export: shows a save dialog, writes the SVG string to disk.
#[allow(dead_code)]
pub fn tauri_export_svg(svg: String, selection: bool, notifications: Notifications) {
    let name = if selection {
        "selection.svg"
    } else {
        "canvas.svg"
    };
    tauri_export_svg_named(svg, name.to_string(), notifications);
}

/// Tauri-native SVG export with a custom default filename.
pub fn tauri_export_svg_named(svg: String, default_name: String, notifications: Notifications) {
    spawn_local(async move {
        let dir = crate::ui::settings::resolve_default_dir().await;
        let Some(path) =
            crate::tauri_bridge::pick_save_path_svg(&default_name, dir.as_deref()).await
        else {
            return;
        };
        let path = with_extension(path, "svg");
        match crate::tauri_bridge::save_file(&path, &svg).await {
            Ok(()) => notify::info(notifications, format!("Exported {}", file_name(&path))),
            Err(e) => notify::error(notifications, format!("Could not export the image: {e}")),
        }
    });
}

/// Tauri-native PNG export: renders SVG to canvas, converts to blob, saves as PNG.
#[allow(dead_code)]
pub fn tauri_export_png(svg: String, selection: bool, notifications: Notifications) {
    let name = if selection {
        "selection.png"
    } else {
        "canvas.png"
    };
    tauri_export_png_named(svg, name.to_string(), notifications);
}

/// Tauri-native PNG export with a custom default filename.
pub fn tauri_export_png_named(svg: String, default_name: String, notifications: Notifications) {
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
        let ab_promise = js_sys::Promise::new(&mut {
            let blob2 = blob.clone();
            move |resolve: js_sys::Function, reject: js_sys::Function| {
                let reader = web_sys::FileReader::new().expect("FileReader");
                let reader_c = reader.clone();
                let reject_err = reject.clone();
                let reject_now = reject.clone();
                let cb = wasm_bindgen::closure::Closure::once(move || match reader_c.result() {
                    Ok(val) if !val.is_null() && !val.is_undefined() => {
                        let _ = resolve.call1(&JsValue::null(), &val);
                    }
                    _ => {
                        let _ = reject.call0(&JsValue::null());
                    }
                });
                reader.set_onload(Some(cb.as_ref().unchecked_ref()));
                cb.forget();
                let err_cb = wasm_bindgen::closure::Closure::once(move || {
                    let _ = reject_err.call0(&JsValue::null());
                });
                reader.set_onerror(Some(err_cb.as_ref().unchecked_ref()));
                err_cb.forget();
                if reader.read_as_array_buffer(&blob2).is_err() {
                    let _ = reject_now.call0(&JsValue::null());
                }
            }
        });
        if let Ok(val) = wasm_bindgen_futures::JsFuture::from(ab_promise).await {
            if val.is_null() || val.is_undefined() {
                notify::error(notifications, "Could not render the PNG export.");
                return;
            }
            let uint8 = js_sys::Uint8Array::new(&val);
            let bytes = uint8.to_vec();
            match crate::tauri_bridge::save_file_binary(&path, &bytes).await {
                Ok(()) => notify::info(notifications, format!("Exported {}", file_name(&path))),
                Err(e) => notify::error(notifications, format!("Could not export the image: {e}")),
            }
        } else {
            notify::error(notifications, "Could not render the PNG export.");
        }
    });
}

/// Tauri-native PDF export with a custom default filename.
pub fn tauri_export_pdf_named(bytes: Vec<u8>, default_name: String, notifications: Notifications) {
    spawn_local(async move {
        let dir = crate::ui::settings::resolve_default_dir().await;
        let Some(path) =
            crate::tauri_bridge::pick_save_path_pdf(&default_name, dir.as_deref()).await
        else {
            return;
        };
        let path = with_extension(path, "pdf");
        match crate::tauri_bridge::save_file_binary(&path, &bytes).await {
            Ok(()) => notify::info(notifications, format!("Exported {}", file_name(&path))),
            Err(e) => notify::error(notifications, format!("Could not export the PDF: {e}")),
        }
    });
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
        let page = crate::pdf::render_scene_to_pdf_page(&elements, bounds, bg);
        pages.push(page);
    }

    let pdf_bytes = crate::pdf::build_pdf(&pages, "Frames Gallery");
    let filename = "frames-gallery.pdf".to_string();

    if crate::tauri_bridge::is_tauri() {
        tauri_export_pdf_named(pdf_bytes, filename, notifications);
    } else {
        download_bytes(&pdf_bytes, &filename, "application/pdf");
        notify::info(
            notifications,
            format!("Exported {} frames to {}", pages.len(), filename),
        );
    }
}

/// Export a single frame as a 1-page PDF document.
pub fn export_frame_pdf(
    scene: &Scene,
    frame_id: ElementId,
    bg: Theme,
    notifications: Notifications,
) {
    use crate::model::elements::Bounds;

    let Some(Element::Frame(frame)) = scene.element_by_id(frame_id) else {
        notify::error(notifications, "Select a frame to export.");
        return;
    };

    let bounds = frame.bounds();
    let stem = frame_filename_stem(&frame.name, frame.frame_order);
    let elements = scene.elements_in_view(bounds);
    let page = crate::pdf::render_scene_to_pdf_page(&elements, bounds, bg);
    let filename = format!("{stem}.pdf");
    let pdf_bytes = crate::pdf::build_pdf(&[page], &stem);

    if crate::tauri_bridge::is_tauri() {
        tauri_export_pdf_named(pdf_bytes, filename, notifications);
    } else {
        download_bytes(&pdf_bytes, &filename, "application/pdf");
        notify::info(notifications, format!("Exported {filename}"));
    }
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

    if crate::tauri_bridge::is_tauri() {
        tauri_export_pdf_named(pdf_bytes, filename, notifications);
    } else {
        download_bytes(&pdf_bytes, &filename, "application/pdf");
        notify::info(notifications, format!("Exported {filename}"));
    }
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

    if crate::tauri_bridge::is_tauri() {
        tauri_export_pdf_named(pdf_bytes, filename, notifications);
    } else {
        download_bytes(&pdf_bytes, &filename, "application/pdf");
        notify::info(notifications, format!("Exported {filename}"));
    }
}

/// Export the canvas or selection as a PDF document.
#[allow(dead_code)]
pub fn export_canvas_pdf(
    scene: &Scene,
    viewport: &Viewport,
    screen: Point,
    selected: Option<&[ElementId]>,
    bg: Theme,
    notifications: Notifications,
) {
    let default_name = if selected.is_some_and(|ids| !ids.is_empty()) {
        "selection.pdf".to_string()
    } else {
        "canvas.pdf".to_string()
    };
    export_canvas_pdf_named(
        scene,
        viewport,
        screen,
        selected,
        bg,
        default_name,
        notifications,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::elements::rect::Rectangle;
    use crate::model::elements::{EdgeStyle, StrokeStyle};
    use crate::model::ElementData;

    #[test]
    fn full_export_uses_the_screen_pixel_size() {
        let scene = Scene::new();
        let svg = scene_to_svg(
            &scene,
            &Viewport::default(),
            Point::new(800.0, 600.0),
            None,
            Theme::Storm,
        );
        assert!(svg.contains(r#"width="800""#));
        assert!(svg.contains(r#"height="600""#));
        assert!(svg.contains("viewBox="));
        assert!(svg.contains(r##"fill="#1a1b26""##));
    }

    #[test]
    fn selection_export_is_sized_to_the_selection_bounds() {
        let mut scene = Scene::new();
        let mut rect = Rectangle {
            data: ElementData::new(0),
        };
        rect.data.world_point = Point::new(10.0, 20.0);
        rect.data.width = 100.0;
        rect.data.height = 50.0;
        scene.add_element(Element::Rectangle(rect));

        let svg = scene_to_svg(
            &scene,
            &Viewport::default(),
            Point::new(800.0, 600.0),
            Some(&[1]),
            Theme::Paper,
        );
        assert!(svg.contains(r#"width="120""#));
        assert!(svg.contains(r#"height="70""#));
    }

    #[test]
    fn rectangle_export_keeps_corners_and_dashes() {
        let mut scene = Scene::new();
        let mut rect = Rectangle {
            data: ElementData::new(0),
        };
        rect.data.style.edge_style = EdgeStyle::Rounded;
        rect.data.style.roundness = 12.0;
        rect.data.style.stroke_style = StrokeStyle::Dashed;
        scene.add_element(Element::Rectangle(rect));

        let svg = scene_to_svg_crop(&scene, Rect::new(0.0, 0.0, 200.0, 200.0), Theme::Storm);
        assert!(svg.contains(r#"rx="12""#));
        assert!(svg.contains(r#"stroke-dasharray="6 3""#));
    }

    #[test]
    fn image_export_embeds_the_data_url_and_rotation() {
        use crate::model::elements::image::Image;

        let mut scene = Scene::new();
        let image = Image::new(
            "data:image/png;base64,AAAA".into(),
            100.0,
            50.0,
            Point::new(50.0, 25.0),
        );
        scene.add_element(Element::Image(image));

        let svg = scene_to_svg_crop(&scene, Rect::new(0.0, 0.0, 200.0, 200.0), Theme::Storm);
        assert!(svg.contains(r#"<image x="0" y="0" width="100" height="50""#));
        assert!(svg.contains(r#"href="data:image/png;base64,AAAA""#));
        assert!(svg.contains(r#"preserveAspectRatio="none""#));
    }

    #[test]
    fn text_content_is_escaped() {
        assert_eq!(escape_xml_text("a & <b>"), "a &amp; &lt;b&gt;");
    }

    #[test]
    fn font_data_is_embedded_in_the_svg_root() {
        let css = font_face_css(&["AAAA".to_string(), "BBBB".to_string()]);
        let svg = inject_styles(
            r#"<svg xmlns="http://www.w3.org/2000/svg"><rect/></svg>"#.to_string(),
            &css,
        );
        assert!(svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg"><style>@font-face"#));
        assert!(svg.contains("data:font/ttf;base64,AAAA"));
        assert!(svg.contains("data:font/ttf;base64,BBBB"));
        assert!(svg.contains("font-style: normal"));
        assert!(svg.contains("font-style: italic"));
        assert!(svg.contains(r#"<rect/></svg>"#));
    }

    #[test]
    fn chart_export_includes_bars_and_labels() {
        use crate::model::elements::chart::{Chart, ChartKind};
        use crate::model::Color;

        let mut scene = Scene::new();
        let mut chart = Chart::new_at(
            Point::new(150.0, 120.0),
            ChartKind::Bar,
            Color::new(Color::WHITE),
        );
        chart.title = "Quarterly Sales".to_string();
        scene.add_element(Element::Chart(chart));

        let svg = scene_to_svg_crop(&scene, Rect::new(0.0, 0.0, 400.0, 300.0), Theme::Storm);
        assert!(svg.contains("Quarterly Sales"));
        assert!(svg.contains("Q1"));
        assert!(svg.contains("<rect"));
    }

    #[test]
    fn frame_export_renders_rect_with_preset_size() {
        use crate::model::elements::frame::{Frame, FrameOrientation, FramePreset};

        let mut scene = Scene::new();
        let mut frame = Frame {
            data: ElementData::new(0),
            name: "Frame 1".to_string(),
            preset: FramePreset::A4,
            orientation: FrameOrientation::Portrait,
            frame_order: 1,
        };
        frame.apply_preset(FramePreset::A4, FrameOrientation::Portrait);
        scene.add_element(Element::Frame(frame));

        let svg = scene_to_svg_crop(&scene, Rect::new(0.0, 0.0, 1000.0, 1300.0), Theme::Paper);
        assert!(svg.contains(r#"<rect x="0" y="0" width="794" height="1123""#));
    }

    #[test]
    fn frame_filename_stem_sanitizes_titles() {
        assert_eq!(frame_filename_stem("Frame 1", 1), "frame-1");
        assert_eq!(
            frame_filename_stem("  Cover Page / Intro! ", 2),
            "cover-page-intro"
        );
        assert_eq!(frame_filename_stem("", 3), "frame-3");
    }

    #[test]
    fn document_stem_extracts_clean_filename_stem() {
        assert_eq!(
            document_stem(Some("/home/user/drawings/architecture.skea"), "canvas"),
            "architecture"
        );
        assert_eq!(
            document_stem(Some("C:\\drawings\\flowchart.SKEA"), "canvas"),
            "flowchart"
        );
        assert_eq!(document_stem(None, "canvas"), "canvas");
        assert_eq!(document_stem(Some(".skea"), "canvas"), "canvas");
    }

    #[test]
    fn thumbnail_crop_returns_none_for_empty_scene() {
        let scene = Scene::new();
        assert!(preview_crop_rect(&scene).is_none());
        assert!(scene_to_thumbnail_svg(&scene, Theme::Storm, 480, 300).is_none());
    }

    #[test]
    fn thumbnail_crop_prioritizes_named_cover_frame() {
        use crate::model::elements::frame::{Frame, FrameOrientation, FramePreset};

        let mut scene = Scene::new();
        let mut rect = Rectangle {
            data: ElementData::new(0),
        };
        rect.data.world_point = Point::new(500.0, 500.0);
        rect.data.width = 100.0;
        rect.data.height = 100.0;
        scene.add_element(Element::Rectangle(rect));

        let mut cover = Frame {
            data: ElementData::new(0),
            name: "Cover".to_string(),
            preset: FramePreset::Freehand,
            orientation: FrameOrientation::Landscape,
            frame_order: 1,
        };
        cover.data.world_point = Point::new(10.0, 20.0);
        cover.data.width = 400.0;
        cover.data.height = 200.0;
        scene.add_element(Element::Frame(cover));

        let crop = preview_crop_rect(&scene).unwrap();
        assert_eq!(crop, Rect::new(10.0, 20.0, 400.0, 200.0));

        let svg = scene_to_thumbnail_svg(&scene, Theme::Storm, 200, 150).unwrap();
        assert!(svg.contains(r#"width="200""#));
        assert!(svg.contains(r#"height="150""#));
        assert!(svg.contains(r#"viewBox="10 -30 400 300""#));

        // Tall cover frame (100x400) centers horizontally to fill 16:10 (480x300).
        let tall = frame_crop_to_aspect(Rect::new(0.0, 0.0, 100.0, 400.0), 480.0 / 300.0);
        assert_eq!(tall, Rect::new(-270.0, 0.0, 640.0, 400.0));
    }
}
