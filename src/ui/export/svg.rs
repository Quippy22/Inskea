use crate::canvas::settings::Theme;
use crate::canvas::{combined_bounds, Viewport};
use crate::model::elements::utils::fill_paint;
use crate::model::{Element, ElementData, ElementId, Point, Rect, Scene};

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
pub(super) fn frame_crop_to_aspect(crop: Rect, target_aspect: f64) -> Rect {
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

/// `width`/`height` give the SVG an intrinsic pixel size. Without them an SVG
/// loaded into an `<img>` falls back to a default 300×150 raster for PNG
/// export, regardless of the drawing's size.
fn svg_document(view: Rect, width: f64, height: f64, bg: Theme, body: &str) -> String {
    let (x, y, w, h) = (view.x, view.y, view.w, view.h);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{width}" height="{height}" viewBox="{x} {y} {w} {h}"><rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{}"/>{body}</svg>"#,
        bg.canvas()
    )
}

/// Escape text content for XML. Attribute values in this exporter are numeric
/// or palette-derived, so only text content needs this.
pub(super) fn escape_xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn wrap_rotation(content: String, data: &ElementData) -> String {
    if data.rotation == 0.0 {
        content
    } else {
        let cx = data.world_point.x + data.width / 2.0;
        let cy = data.world_point.y + data.height / 2.0;
        let deg = data.rotation.to_degrees();
        format!(r#"<g transform="rotate({deg} {cx} {cy})">{content}</g>"#)
    }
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
            let fill = fill_paint(&r.data.style.fill_color);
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
            wrap_rotation(rect, &r.data)
        }
        Element::Ellipse(e) => {
            let fill = fill_paint(&e.data.style.fill_color);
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
            wrap_rotation(ellipse, &e.data)
        }
        Element::Line(l) => {
            let d = crate::model::elements::path::path_d(&l.points, l.line_style.curve_mode);
            let opacity = l.data.style.opacity;
            let linejoin = l.data.style.edge_style.stroke_linejoin();
            let linecap = l.data.style.edge_style.stroke_linecap();
            let dash = l.data.style.stroke_style.stroke_dasharray();
            let stroke = l.data.style.stroke_color.to_hex();
            let sw = l.data.style.stroke_width;
            let attrs = format!(
                r#"stroke-linecap="{linecap}" stroke-linejoin="{linejoin}" stroke-dasharray="{dash}""#
            );
            let mut out = format!(
                r#"<path d="{d}" fill="none" stroke="{stroke}" stroke-width="{sw}" {attrs} opacity="{opacity}"/>"#,
            );
            if l.points.len() >= 2 {
                let start = l.line_style.has_start_arrowhead.then(|| {
                    crate::model::elements::utils::arrowhead_polyline(
                        &l.points[1],
                        &l.points[0],
                        sw,
                    )
                });
                let end = l.line_style.has_end_arrowhead.then(|| {
                    crate::model::elements::utils::arrowhead_polyline(
                        &l.points[l.points.len() - 2],
                        &l.points[l.points.len() - 1],
                        sw,
                    )
                });
                for pts in [start, end].into_iter().flatten() {
                    if !pts.is_empty() {
                        let _ = write!(
                            out,
                            r#"<polyline points="{pts}" fill="none" stroke="{stroke}" stroke-width="{sw}" {attrs} opacity="{opacity}"/>"#,
                        );
                    }
                }
            }
            out
        }
        Element::Connector(c) => {
            let opacity = c.data.style.opacity;
            let linejoin = c.data.style.edge_style.stroke_linejoin();
            let linecap = c.data.style.edge_style.stroke_linecap();
            let dash = c.data.style.stroke_style.stroke_dasharray();
            let stroke = c.data.style.stroke_color.to_hex();
            let sw = c.data.style.stroke_width;
            let attrs = format!(
                r#"stroke-linecap="{linecap}" stroke-linejoin="{linejoin}" stroke-dasharray="{dash}""#
            );
            let mut out = format!(
                r#"<path d="{}" fill="none" stroke="{stroke}" stroke-width="{sw}" {attrs} opacity="{opacity}"/>"#,
                c.path_d(),
            );
            let (start_arrow, end_arrow) = c.arrowheads(sw);
            for pts in [start_arrow, end_arrow].into_iter().flatten() {
                if !pts.is_empty() {
                    let _ = write!(
                        out,
                        r#"<polyline points="{pts}" fill="none" stroke="{stroke}" stroke-width="{sw}" {attrs} opacity="{opacity}"/>"#,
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
            wrap_rotation(out, &t.data)
        }
        Element::Freehand(f) => {
            let d = crate::model::elements::freehand::build_smooth_path(&f.points);
            format!(
                r#"<path d="{}" fill="none" stroke="{}" stroke-width="{}" stroke-linecap="{}" stroke-linejoin="{}" stroke-dasharray="{}" opacity="{}"/>"#,
                d,
                f.data.style.stroke_color.to_hex(),
                f.data.style.stroke_width,
                f.data.style.edge_style.stroke_linecap(),
                f.data.style.edge_style.stroke_linejoin(),
                f.data.style.stroke_style.stroke_dasharray(),
                f.data.style.opacity,
            )
        }
        Element::Image(i) => {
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
            wrap_rotation(image, &i.data)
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
            wrap_rotation(format!(r#"<g opacity="{opacity}">{inner}</g>"#), &c.data)
        }
        Element::Frame(f) => {
            let fill = fill_paint(&f.data.style.fill_color);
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
            wrap_rotation(rect, &f.data)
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
