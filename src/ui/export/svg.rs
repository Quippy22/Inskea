use crate::canvas::settings::Theme;
use crate::canvas::Viewport;
use crate::model::elements::utils::write_coord;
use crate::model::elements::Bounds;
use crate::model::{Color, Element, ElementData, ElementId, Point, Rect, Scene};
use std::fmt::Write;

/// Streaming zero-clone SVG writer that appends every element directly into a
/// single pre-sized output buffer, grouping consecutive elements that share a
/// non-zero chunk origin under one `<g transform="translate(...)">`.
struct SvgWriter {
    buf: String,
    active_origin: Option<Point>,
}

impl SvgWriter {
    fn new(view: Rect, width: f64, height: f64, bg: Theme, estimated_elements: usize) -> Self {
        let mut buf = String::with_capacity(estimated_elements * 192 + 256);
        let (x, y, w, h) = (view.x, view.y, view.w, view.h);
        let _ = write!(
            buf,
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{width}" height="{height}" viewBox="{x} {y} {w} {h}"><rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{}"/>"#,
            bg.canvas()
        );
        Self {
            buf,
            active_origin: None,
        }
    }

    fn finish(mut self) -> String {
        self.close_origin_group();
        self.buf.push_str("</svg>");
        self.buf
    }

    fn set_origin(&mut self, origin: Point) {
        let wanted = (origin.x != 0.0 || origin.y != 0.0).then_some(origin);
        if self.active_origin == wanted {
            return;
        }
        self.close_origin_group();
        if let Some(o) = wanted {
            self.buf.push_str(r#"<g transform="translate("#);
            write_coord(&mut self.buf, o.x);
            self.buf.push(' ');
            write_coord(&mut self.buf, o.y);
            self.buf.push_str(r#")">"#);
            self.active_origin = Some(o);
        }
    }

    fn close_origin_group(&mut self) {
        if self.active_origin.take().is_some() {
            self.buf.push_str("</g>");
        }
    }

    #[inline]
    fn write_fill(&mut self, fill: Option<Color>) {
        match fill {
            Some(c) => c.write_hex(&mut self.buf),
            None => self.buf.push_str("none"),
        }
    }

    #[inline]
    fn open_rotation(&mut self, data: &ElementData) -> bool {
        if data.rotation == 0.0 {
            return false;
        }
        let cx = data.world_point.x + data.width / 2.0;
        let cy = data.world_point.y + data.height / 2.0;
        let deg = data.rotation.to_degrees();
        let _ = write!(self.buf, r#"<g transform="rotate({deg} {cx} {cy})">"#);
        true
    }

    #[inline]
    fn close_rotation(&mut self, rotated: bool) {
        if rotated {
            self.buf.push_str("</g>");
        }
    }

    fn write_element(&mut self, el: &Element, origin: Point) {
        self.set_origin(origin);

        // Path-hosted embedded labels wrap the shape body in a `<g mask="...">`,
        // so check whether a mask is needed before emitting the body.
        let label_layout = el.data().embedded_text.as_ref().and_then(|label| {
            (!label.wrapped.raw.is_empty())
                .then(|| crate::model::elements::embedded_text::layout_for_element(el))
                .flatten()
                .map(|layout| (label, layout))
        });

        let mask_open = if let Some((_, ref layout)) = label_layout {
            if let Some(bounds) = layout.path_bounds {
                let id = crate::model::elements::embedded_text::mask_id(el.data());
                let margin = 16.0;
                let (x, y) = (bounds.x - margin, bounds.y - margin);
                let (width, height) = (bounds.w + margin * 2.0, bounds.h + margin * 2.0);
                let mask_x = layout.center.x - layout.mask_width / 2.0;
                let mask_y = layout.center.y - layout.height / 2.0;
                let mask_height = layout.height + layout.font_size * 0.35;
                let _ = write!(
                    self.buf,
                    r#"<defs><mask id="{id}" maskUnits="userSpaceOnUse" x="{x}" y="{y}" width="{width}" height="{height}"><rect x="{x}" y="{y}" width="{width}" height="{height}" fill="white"/><rect x="{mask_x}" y="{mask_y}" width="{}" height="{mask_height}" fill="black"/></mask></defs><g mask="url(#{id})">"#,
                    layout.mask_width,
                );
                true
            } else {
                false
            }
        } else {
            false
        };

        self.write_element_body(el);

        if mask_open {
            self.buf.push_str("</g>");
        }

        if let Some((label, layout)) = label_layout {
            let rotated = layout.rotation != 0.0;
            if rotated {
                let deg = layout.rotation.to_degrees();
                let _ = write!(
                    self.buf,
                    r#"<g transform="rotate({deg} {} {})">"#,
                    layout.center.x, layout.center.y
                );
            }
            let _ = write!(
                self.buf,
                r#"<text x="{}" y="{}" text-anchor="middle" font-size="{}" font-family="{}" fill=""#,
                layout.center.x,
                layout.center.y - layout.height / 2.0
                    + layout.font_size * crate::model::elements::text::TEXT_ASCENT_RATIO,
                layout.font_size,
                crate::model::elements::text::FONT_STACK,
            );
            label.color.write_hex(&mut self.buf);
            let _ = write!(self.buf, r#"" opacity="{}">"#, el.data().style.opacity);
            for (index, line) in layout.lines.iter().enumerate() {
                let dy = if index == 0 { "0" } else { "1.2em" };
                let _ = write!(self.buf, r#"<tspan x="{}" dy="{dy}">"#, layout.center.x);
                write_escaped_xml(&mut self.buf, line);
                self.buf.push_str("</tspan>");
            }
            self.buf.push_str("</text>");
            self.close_rotation(rotated);
        }
    }

    fn write_element_body(&mut self, el: &Element) {
        match el {
            Element::Rectangle(r) => {
                let rotated = self.open_rotation(&r.data);
                let (rx, ry) = match r.data.style.edge_style {
                    crate::model::elements::EdgeStyle::Rounded => {
                        (r.data.style.roundness, r.data.style.roundness)
                    }
                    crate::model::elements::EdgeStyle::Sharp => (0.0, 0.0),
                };
                self.buf.push_str(r#"<rect x=""#);
                write_coord(&mut self.buf, r.data.world_point.x);
                self.buf.push_str(r#"" y=""#);
                write_coord(&mut self.buf, r.data.world_point.y);
                self.buf.push_str(r#"" width=""#);
                write_coord(&mut self.buf, r.data.width);
                self.buf.push_str(r#"" height=""#);
                write_coord(&mut self.buf, r.data.height);
                self.buf.push_str(r#"" rx=""#);
                write_coord(&mut self.buf, rx);
                self.buf.push_str(r#"" ry=""#);
                write_coord(&mut self.buf, ry);
                self.buf.push_str(r#"" fill=""#);
                self.write_fill(r.data.style.fill_color);
                self.buf.push_str(r#"" stroke=""#);
                r.data.style.stroke_color.write_hex(&mut self.buf);
                self.buf.push_str(r#"" stroke-width=""#);
                write_coord(&mut self.buf, r.data.style.stroke_width);
                let _ = write!(
                    self.buf,
                    r#"" stroke-dasharray="{}" stroke-linejoin="{}" opacity="{}"/>"#,
                    r.data.style.stroke_style.stroke_dasharray(),
                    r.data.style.edge_style.stroke_linejoin(),
                    r.data.style.opacity,
                );
                self.close_rotation(rotated);
            }
            Element::Ellipse(e) => {
                let rotated = self.open_rotation(&e.data);
                let cx = e.data.world_point.x + e.data.width / 2.0;
                let cy = e.data.world_point.y + e.data.height / 2.0;
                self.buf.push_str(r#"<ellipse cx=""#);
                write_coord(&mut self.buf, cx);
                self.buf.push_str(r#"" cy=""#);
                write_coord(&mut self.buf, cy);
                self.buf.push_str(r#"" rx=""#);
                write_coord(&mut self.buf, e.data.width / 2.0);
                self.buf.push_str(r#"" ry=""#);
                write_coord(&mut self.buf, e.data.height / 2.0);
                self.buf.push_str(r#"" fill=""#);
                self.write_fill(e.data.style.fill_color);
                self.buf.push_str(r#"" stroke=""#);
                e.data.style.stroke_color.write_hex(&mut self.buf);
                self.buf.push_str(r#"" stroke-width=""#);
                write_coord(&mut self.buf, e.data.style.stroke_width);
                let _ = write!(
                    self.buf,
                    r#"" stroke-dasharray="{}" stroke-linejoin="{}" opacity="{}"/>"#,
                    e.data.style.stroke_style.stroke_dasharray(),
                    e.data.style.edge_style.stroke_linejoin(),
                    e.data.style.opacity,
                );
                self.close_rotation(rotated);
            }
            Element::Line(l) => {
                let opacity = l.data.style.opacity;
                let linejoin = l.data.style.edge_style.stroke_linejoin();
                let linecap = l.data.style.edge_style.stroke_linecap();
                let dash = l.data.style.stroke_style.stroke_dasharray();
                let sw = l.data.style.stroke_width;
                self.buf.push_str(r#"<path d=""#);
                crate::model::elements::path::path_d_into(
                    &l.points,
                    l.line_style.curve_mode,
                    &mut self.buf,
                );
                self.buf.push_str(r#"" fill="none" stroke=""#);
                l.data.style.stroke_color.write_hex(&mut self.buf);
                let _ = write!(
                    self.buf,
                    r#"" stroke-width="{sw}" stroke-linecap="{linecap}" stroke-linejoin="{linejoin}" stroke-dasharray="{dash}" opacity="{opacity}"/>"#,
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
                            self.buf.push_str(r#"<polyline points=""#);
                            self.buf.push_str(&pts);
                            self.buf.push_str(r#"" fill="none" stroke=""#);
                            l.data.style.stroke_color.write_hex(&mut self.buf);
                            let _ = write!(
                                self.buf,
                                r#"" stroke-width="{sw}" stroke-linecap="{linecap}" stroke-linejoin="{linejoin}" stroke-dasharray="{dash}" opacity="{opacity}"/>"#,
                            );
                        }
                    }
                }
            }
            Element::Connector(c) => {
                let opacity = c.data.style.opacity;
                let linejoin = c.data.style.edge_style.stroke_linejoin();
                let linecap = c.data.style.edge_style.stroke_linecap();
                let dash = c.data.style.stroke_style.stroke_dasharray();
                let sw = c.data.style.stroke_width;
                self.buf.push_str(r#"<path d=""#);
                self.buf.push_str(&c.path_d());
                self.buf.push_str(r#"" fill="none" stroke=""#);
                c.data.style.stroke_color.write_hex(&mut self.buf);
                let _ = write!(
                    self.buf,
                    r#"" stroke-width="{sw}" stroke-linecap="{linecap}" stroke-linejoin="{linejoin}" stroke-dasharray="{dash}" opacity="{opacity}"/>"#,
                );
                let (start_arrow, end_arrow) = c.arrowheads(sw);
                for pts in [start_arrow, end_arrow].into_iter().flatten() {
                    if !pts.is_empty() {
                        self.buf.push_str(r#"<polyline points=""#);
                        self.buf.push_str(&pts);
                        self.buf.push_str(r#"" fill="none" stroke=""#);
                        c.data.style.stroke_color.write_hex(&mut self.buf);
                        let _ = write!(
                            self.buf,
                            r#"" stroke-width="{sw}" stroke-linecap="{linecap}" stroke-linejoin="{linejoin}" stroke-dasharray="{dash}" opacity="{opacity}"/>"#,
                        );
                    }
                }
            }
            Element::Text(t) => {
                let rotated = self.open_rotation(&t.data);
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
                let _ = write!(
                    self.buf,
                    r#"<text x="{anchor_x}" y="{}" text-anchor="{anchor}" font-size="{fs}" font-family="{}" fill=""#,
                    t.data.world_point.y + fs * crate::model::elements::text::TEXT_ASCENT_RATIO,
                    crate::model::elements::text::FONT_STACK,
                );
                t.data.style.stroke_color.write_hex(&mut self.buf);
                let _ = write!(self.buf, r#"" opacity="{}">"#, t.data.style.opacity);
                for (i, line) in t.wrapped.lines.iter().enumerate() {
                    let dy = if i == 0 { 0.0 } else { fs * 1.2 };
                    let _ = write!(self.buf, r#"<tspan x="{anchor_x}" dy="{dy}">"#);
                    write_escaped_xml(&mut self.buf, line);
                    self.buf.push_str("</tspan>");
                }
                self.buf.push_str("</text>");
                self.close_rotation(rotated);
            }
            Element::Freehand(f) => {
                self.buf.push_str(r#"<path d=""#);
                crate::model::elements::freehand::build_smooth_path_into(&f.points, &mut self.buf);
                self.buf.push_str(r#"" fill="none" stroke=""#);
                f.data.style.stroke_color.write_hex(&mut self.buf);
                let _ = write!(
                    self.buf,
                    r#"" stroke-width="{}" stroke-linecap="{}" stroke-linejoin="{}" stroke-dasharray="{}" opacity="{}"/>"#,
                    f.data.style.stroke_width,
                    f.data.style.edge_style.stroke_linecap(),
                    f.data.style.edge_style.stroke_linejoin(),
                    f.data.style.stroke_style.stroke_dasharray(),
                    f.data.style.opacity,
                );
            }
            Element::Image(i) => {
                let rotated = self.open_rotation(&i.data);
                let _ = write!(
                    self.buf,
                    r#"<image x="{}" y="{}" width="{}" height="{}" href="{}" xlink:href="{}" preserveAspectRatio="none" opacity="{}"/>"#,
                    i.data.world_point.x,
                    i.data.world_point.y,
                    i.data.width,
                    i.data.height,
                    i.src,
                    i.src,
                    i.data.style.opacity,
                );
                self.close_rotation(rotated);
            }
            Element::Chart(c) => {
                let rotated = self.open_rotation(&c.data);
                let sg = c.scene_graph();
                let _ = write!(self.buf, r#"<g opacity="{}">"#, c.data.style.opacity);
                if let Some(r) = sg.card {
                    let _ = write!(
                        self.buf,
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
                        self.buf,
                        r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{}" stroke-width="{}" stroke-dasharray="{}" opacity="{}"/>"#,
                        l.x1,
                        l.y1,
                        l.x2,
                        l.y2,
                        l.stroke,
                        l.stroke_width,
                        l.stroke_dasharray,
                        l.opacity,
                    );
                }
                for r in sg.rects {
                    let _ = write!(
                        self.buf,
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
                        self.buf,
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
                        self.buf,
                        r#"<circle cx="{}" cy="{}" r="{}" fill="{}" stroke="{}" stroke-width="{}"/>"#,
                        ci.cx, ci.cy, ci.r, ci.fill, ci.stroke, ci.stroke_width,
                    );
                }
                for t in sg.texts {
                    let weight = if t.bold { "600" } else { "400" };
                    let _ = write!(
                        self.buf,
                        r#"<text x="{}" y="{}" text-anchor="{}" font-size="{}" font-family="{}" font-weight="{weight}" fill="{}" opacity="{}">"#,
                        t.x,
                        t.y,
                        t.anchor,
                        t.font_size,
                        crate::model::elements::text::FONT_STACK,
                        t.fill,
                        t.opacity,
                    );
                    write_escaped_xml(&mut self.buf, &t.text);
                    self.buf.push_str("</text>");
                }
                self.buf.push_str("</g>");
                self.close_rotation(rotated);
            }
            Element::Frame(f) => {
                let rotated = self.open_rotation(&f.data);
                self.buf.push_str(r#"<rect x=""#);
                write_coord(&mut self.buf, f.data.world_point.x);
                self.buf.push_str(r#"" y=""#);
                write_coord(&mut self.buf, f.data.world_point.y);
                self.buf.push_str(r#"" width=""#);
                write_coord(&mut self.buf, f.data.width);
                self.buf.push_str(r#"" height=""#);
                write_coord(&mut self.buf, f.data.height);
                self.buf.push_str(r#"" fill=""#);
                self.write_fill(f.data.style.fill_color);
                self.buf.push_str(r#"" stroke=""#);
                f.data.style.stroke_color.write_hex(&mut self.buf);
                let _ = write!(
                    self.buf,
                    r#"" stroke-width="1.5" stroke-linejoin="miter" opacity="{}"/>"#,
                    f.data.style.opacity,
                );
                self.close_rotation(rotated);
            }
        }
    }
}

/// SVG export: walks elements without cloning and builds a minimal SVG string.
/// When `selected` is `Some` and non-empty, only matching elements are
/// included and the viewBox is set to the tight bounds of the selection.
pub fn scene_to_svg(
    scene: &Scene,
    viewport: &Viewport,
    screen: Point,
    selected: Option<&[ElementId]>,
    bg: Theme,
) -> String {
    match selected {
        Some(ids) if !ids.is_empty() => {
            let mut bounds: Option<Rect> = None;
            let ordered = scene.ordered_ids_for(ids);
            for &id in &ordered {
                scene.with_element(id, |el, origin| {
                    let b = el.bounds();
                    let wb = Rect::new(b.x + origin.x, b.y + origin.y, b.w, b.h);
                    bounds = Some(match bounds {
                        Some(acc) => acc.union(&wb),
                        None => wb,
                    });
                });
            }
            let Some(b) = bounds else {
                return String::new();
            };
            let pad = 10.0;
            let view = Rect::new(b.x - pad, b.y - pad, b.w + pad * 2.0, b.h + pad * 2.0);
            let mut writer = SvgWriter::new(view, view.w, view.h, bg, ordered.len());
            for id in ordered {
                scene.with_element(id, |el, origin| writer.write_element(el, origin));
            }
            writer.finish()
        }
        _ => {
            let view = viewport.visible_rect(screen);
            let visible = scene.visible_elements(view);
            let mut writer = SvgWriter::new(view, screen.x, screen.y, bg, visible.len());
            for v in visible {
                writer.write_element(v.element, v.origin);
            }
            writer.finish()
        }
    }
}

pub fn scene_to_svg_crop(scene: &Scene, crop: Rect, bg: Theme) -> String {
    let visible = scene.visible_elements(crop);
    let mut writer = SvgWriter::new(crop, crop.w, crop.h, bg, visible.len());
    for v in visible {
        writer.write_element(v.element, v.origin);
    }
    writer.finish()
}

/// Choose the world-space crop rectangle for a board card preview.
///
/// If the board defines a frame named `Preview`, `Thumbnail`, or `Cover`
/// (case-insensitive), that frame is used directly; otherwise all elements on
/// the board are framed with a small margin.
pub fn preview_crop_rect(scene: &Scene) -> Option<Rect> {
    if let Some(cover) = scene.frames_ordered().into_iter().find(|f| {
        let name = f.name.trim();
        name.eq_ignore_ascii_case("preview")
            || name.eq_ignore_ascii_case("thumbnail")
            || name.eq_ignore_ascii_case("cover")
    }) {
        let b = cover.bounds();
        if b.w > 0.0 && b.h > 0.0 {
            return Some(b);
        }
    }

    let bounds = scene.content_bounds()?;
    let pad = 16.0;
    let w = bounds.w.max(1.0) + pad * 2.0;
    let h = bounds.h.max(1.0) + pad * 2.0;
    Some(Rect::new(bounds.x - pad, bounds.y - pad, w, h))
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
    let visible = scene.visible_elements(crop);
    let mut writer = SvgWriter::new(framed, out_w, out_h, bg, visible.len());
    for v in visible {
        writer.write_element(v.element, v.origin);
    }
    Some(writer.finish())
}

/// Append XML-escaped text content in a single pass with bulk unescaped copies.
fn write_escaped_xml(out: &mut String, text: &str) {
    let bytes = text.as_bytes();
    let mut last = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let replacement = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            _ => continue,
        };
        if i > last {
            out.push_str(&text[last..i]);
        }
        out.push_str(replacement);
        last = i + 1;
    }
    if last < text.len() {
        out.push_str(&text[last..]);
    }
}

/// Escape text content for XML. Attribute values in this exporter are numeric
/// or palette-derived, so only text content needs this.
#[cfg(test)]
pub(super) fn escape_xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    write_escaped_xml(&mut out, text);
    out
}
