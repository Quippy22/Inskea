use crate::canvas::settings::Theme;
use crate::canvas::Viewport;
use crate::model::elements::utils::write_coord;
use crate::model::elements::{Bounds, EdgeStyle};
use crate::model::{Color, Element, ElementData, ElementId, ElementStyle, Point, Rect, Scene};
use std::fmt::Write;

/// Streaming zero-clone SVG writer grouping consecutive elements that share a
/// non-zero chunk origin under one `<g transform="translate(...)">`.
struct SvgWriter {
    buf: String,
    active_origin: Option<Point>,
}

impl SvgWriter {
    fn new(view: Rect, width: f64, height: f64, bg: Theme, est_elements: usize) -> Self {
        let mut buf = String::with_capacity(est_elements * 192 + 256);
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
    fn attr_coord(&mut self, name: &str, v: f64) {
        self.buf.push(' ');
        self.buf.push_str(name);
        self.buf.push_str(r#"=""#);
        write_coord(&mut self.buf, v);
        self.buf.push('"');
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
        let c = data.center();
        let _ = write!(
            self.buf,
            r#"<g transform="rotate({} {} {})">"#,
            data.rotation.to_degrees(),
            c.x,
            c.y
        );
        true
    }

    #[inline]
    fn close_g(&mut self, open: bool) {
        if open {
            self.buf.push_str("</g>");
        }
    }

    fn write_shape_style_close(&mut self, style: &ElementStyle) {
        self.buf.push_str(r#" fill=""#);
        self.write_fill(style.fill_color);
        self.buf.push_str(r#"" stroke=""#);
        style.stroke_color.write_hex(&mut self.buf);
        self.buf.push('"');
        self.attr_coord("stroke-width", style.stroke_width);
        let _ = write!(
            self.buf,
            r#" stroke-dasharray="{}" stroke-linejoin="{}" opacity="{}"/>"#,
            style.stroke_style.stroke_dasharray(),
            style.edge_style.stroke_linejoin(),
            style.opacity,
        );
    }

    fn write_path_style_close(&mut self, style: &ElementStyle) {
        self.buf.push_str(r#"" fill="none" stroke=""#);
        style.stroke_color.write_hex(&mut self.buf);
        let _ = write!(
            self.buf,
            r#"" stroke-width="{}" stroke-linecap="{}" stroke-linejoin="{}" stroke-dasharray="{}" opacity="{}"/>"#,
            style.stroke_width,
            style.edge_style.stroke_linecap(),
            style.edge_style.stroke_linejoin(),
            style.stroke_style.stroke_dasharray(),
            style.opacity,
        );
    }

    fn write_arrowheads(&mut self, style: &ElementStyle, arrows: [Option<String>; 2]) {
        for pts in arrows.into_iter().flatten().filter(|p| !p.is_empty()) {
            self.buf.push_str(r#"<polyline points=""#);
            self.buf.push_str(&pts);
            self.write_path_style_close(style);
        }
    }

    fn write_element(&mut self, el: &Element, origin: Point) {
        self.set_origin(origin);

        let label_layout = el.data().embedded_text.as_ref().and_then(|label| {
            (!label.wrapped.raw.is_empty())
                .then(|| crate::model::elements::embedded_text::layout_for_element(el))
                .flatten()
                .map(|layout| (label, layout))
        });

        let mask_open = label_layout
            .as_ref()
            .and_then(|(_, l)| l.path_bounds.map(|b| (l, b)))
            .is_some_and(|(layout, bounds)| {
                let id = crate::model::elements::embedded_text::mask_id(el.data());
                let (x, y, w, h) = (
                    bounds.x - 16.0,
                    bounds.y - 16.0,
                    bounds.w + 32.0,
                    bounds.h + 32.0,
                );
                let _ = write!(
                    self.buf,
                    r#"<defs><mask id="{id}" maskUnits="userSpaceOnUse" x="{x}" y="{y}" width="{w}" height="{h}"><rect x="{x}" y="{y}" width="{w}" height="{h}" fill="white"/><rect x="{}" y="{}" width="{}" height="{}" fill="black"/></mask></defs><g mask="url(#{id})">"#,
                    layout.center.x - layout.mask_width / 2.0,
                    layout.center.y - layout.height / 2.0,
                    layout.mask_width,
                    layout.height + layout.font_size * 0.35,
                );
                true
            });

        self.write_element_body(el);
        self.close_g(mask_open);

        if let Some((label, layout)) = label_layout {
            let rotated = layout.rotation != 0.0;
            if rotated {
                let _ = write!(
                    self.buf,
                    r#"<g transform="rotate({} {} {})">"#,
                    layout.rotation.to_degrees(),
                    layout.center.x,
                    layout.center.y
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
            self.close_g(rotated);
        }
    }

    fn write_element_body(&mut self, el: &Element) {
        match el {
            Element::Rectangle(r) => {
                let rot = self.open_rotation(&r.data);
                let radius = match r.data.style.edge_style {
                    EdgeStyle::Rounded => r.data.style.roundness,
                    EdgeStyle::Sharp => 0.0,
                };
                self.buf.push_str("<rect");
                self.attr_coord("x", r.data.world_point.x);
                self.attr_coord("y", r.data.world_point.y);
                self.attr_coord("width", r.data.width);
                self.attr_coord("height", r.data.height);
                self.attr_coord("rx", radius);
                self.attr_coord("ry", radius);
                self.write_shape_style_close(&r.data.style);
                self.close_g(rot);
            }
            Element::Ellipse(e) => {
                let rot = self.open_rotation(&e.data);
                let c = e.data.center();
                self.buf.push_str("<ellipse");
                self.attr_coord("cx", c.x);
                self.attr_coord("cy", c.y);
                self.attr_coord("rx", e.data.width / 2.0);
                self.attr_coord("ry", e.data.height / 2.0);
                self.write_shape_style_close(&e.data.style);
                self.close_g(rot);
            }
            Element::Line(l) => {
                self.buf.push_str(r#"<path d=""#);
                crate::model::elements::path::path_d_into(
                    &l.points,
                    l.line_style.curve_mode,
                    &mut self.buf,
                );
                self.write_path_style_close(&l.data.style);
                if l.points.len() >= 2 {
                    let sw = l.data.style.stroke_width;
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
                    self.write_arrowheads(&l.data.style, [start, end]);
                }
            }
            Element::Connector(c) => {
                self.buf.push_str(r#"<path d=""#);
                self.buf.push_str(&c.path_d());
                self.write_path_style_close(&c.data.style);
                let (s, e) = c.arrowheads(c.data.style.stroke_width);
                self.write_arrowheads(&c.data.style, [s, e]);
            }
            Element::Text(t) => {
                let rot = self.open_rotation(&t.data);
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
                    r#"<text x="{anchor_x}" y="{}" text-anchor="{}" font-size="{fs}" font-family="{}" fill=""#,
                    t.data.world_point.y + fs * crate::model::elements::text::TEXT_ASCENT_RATIO,
                    t.align.anchor(),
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
                self.close_g(rot);
            }
            Element::Freehand(f) => {
                self.buf.push_str(r#"<path d=""#);
                crate::model::elements::freehand::build_smooth_path_into(&f.points, &mut self.buf);
                self.write_path_style_close(&f.data.style);
            }
            Element::Image(i) => {
                let rot = self.open_rotation(&i.data);
                if let Some(crop) = i.active_crop() {
                    let vis = Rect::new(
                        i.data.world_point.x,
                        i.data.world_point.y,
                        i.data.width,
                        i.data.height,
                    );
                    let full = crop.full_image_rect(vis);
                    let clip_id = format!("export-img-crop-{}", i.data.id);
                    let _ = write!(
                        self.buf,
                        r#"<defs><clipPath id="{clip_id}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath></defs><image x="{}" y="{}" width="{}" height="{}" href="{}" xlink:href="{}" preserveAspectRatio="none" opacity="{}" clip-path="url(#{clip_id})"/>"#,
                        vis.x,
                        vis.y,
                        vis.w,
                        vis.h,
                        full.x,
                        full.y,
                        full.w,
                        full.h,
                        i.src,
                        i.src,
                        i.data.style.opacity,
                    );
                } else {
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
                }
                self.close_g(rot);
            }
            Element::Chart(c) => {
                let rot = self.open_rotation(&c.data);
                let sg = c.scene_graph();
                let _ = write!(self.buf, r#"<g opacity="{}">"#, c.data.style.opacity);
                macro_rules! write_rect {
                    ($r:expr) => {{
                        let r = $r;
                        let _ = write!(
                            self.buf,
                            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" ry="{}" fill="{}" fill-opacity="{}" stroke="{}" stroke-width="{}" stroke-dasharray="{}"/>"#,
                            r.x, r.y, r.w, r.h, r.rx, r.rx, r.fill, r.fill_opacity, r.stroke,
                            r.stroke_width, r.stroke_dasharray,
                        );
                    }};
                }
                if let Some(ref card) = sg.card {
                    write_rect!(card);
                }
                for l in &sg.lines {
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
                for r in &sg.rects {
                    write_rect!(r);
                }
                for p in &sg.paths {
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
                for ci in &sg.circles {
                    let _ = write!(
                        self.buf,
                        r#"<circle cx="{}" cy="{}" r="{}" fill="{}" stroke="{}" stroke-width="{}"/>"#,
                        ci.cx, ci.cy, ci.r, ci.fill, ci.stroke, ci.stroke_width,
                    );
                }
                for t in &sg.texts {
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
                self.close_g(rot);
            }
            Element::Frame(f) => {
                let rot = self.open_rotation(&f.data);
                self.buf.push_str("<rect");
                self.attr_coord("x", f.data.world_point.x);
                self.attr_coord("y", f.data.world_point.y);
                self.attr_coord("width", f.data.width);
                self.attr_coord("height", f.data.height);
                self.buf.push_str(r#" fill=""#);
                self.write_fill(f.data.style.fill_color);
                self.buf.push_str(r#"" stroke=""#);
                f.data.style.stroke_color.write_hex(&mut self.buf);
                let _ = write!(
                    self.buf,
                    r#"" stroke-width="1.5" stroke-linejoin="miter" opacity="{}"/>"#,
                    f.data.style.opacity,
                );
                self.close_g(rot);
            }
        }
    }
}

fn write_visible_svg(
    scene: &Scene,
    query: Rect,
    view: Rect,
    width: f64,
    height: f64,
    bg: Theme,
) -> String {
    let visible = scene.visible_elements(query);
    let mut writer = SvgWriter::new(view, width, height, bg, visible.len());
    for v in visible {
        writer.write_element(v.element, v.origin);
    }
    writer.finish()
}

pub fn scene_to_svg(
    scene: &Scene,
    viewport: &Viewport,
    screen: Point,
    selected: Option<&[ElementId]>,
    bg: Theme,
) -> String {
    if let Some(ids) = selected.filter(|ids| !ids.is_empty()) {
        let mut bounds: Option<Rect> = None;
        let ordered = scene.ordered_ids_for(ids);
        for &id in &ordered {
            scene.with_element(id, |el, origin| {
                let b = el.bounds();
                let wb = Rect::new(b.x + origin.x, b.y + origin.y, b.w, b.h);
                bounds = Some(bounds.map_or(wb, |acc| acc.union(&wb)));
            });
        }
        let Some(b) = bounds else {
            return String::new();
        };
        let view = b.padded(10.0);
        let mut writer = SvgWriter::new(view, view.w, view.h, bg, ordered.len());
        for id in ordered {
            scene.with_element(id, |el, origin| writer.write_element(el, origin));
        }
        return writer.finish();
    }
    let view = viewport.visible_rect(screen);
    write_visible_svg(scene, view, view, screen.x, screen.y, bg)
}

pub fn scene_to_svg_crop(scene: &Scene, crop: Rect, bg: Theme) -> String {
    write_visible_svg(scene, crop, crop, crop.w, crop.h, bg)
}

pub fn preview_crop_rect(scene: &Scene) -> Option<Rect> {
    if let Some(cover) = scene.frames_ordered().into_iter().find(|f| {
        let n = f.name.trim();
        n.eq_ignore_ascii_case("preview")
            || n.eq_ignore_ascii_case("thumbnail")
            || n.eq_ignore_ascii_case("cover")
    }) {
        let b = cover.bounds();
        if b.w > 0.0 && b.h > 0.0 {
            return Some(b);
        }
    }
    let b = scene.content_bounds()?;
    Some(Rect::new(
        b.x - 16.0,
        b.y - 16.0,
        b.w.max(1.0) + 32.0,
        b.h.max(1.0) + 32.0,
    ))
}

pub(super) fn frame_crop_to_aspect(crop: Rect, target_aspect: f64) -> Rect {
    let (cw, ch) = (crop.w.max(1.0), crop.h.max(1.0));
    let current = cw / ch;
    if current < target_aspect {
        let w = ch * target_aspect;
        Rect::new(crop.x - (w - cw) * 0.5, crop.y, w, ch)
    } else if current > target_aspect {
        let h = cw / target_aspect;
        Rect::new(crop.x, crop.y - (h - ch) * 0.5, cw, h)
    } else {
        crop
    }
}

pub fn scene_to_thumbnail_svg(scene: &Scene, bg: Theme, max_w: u32, max_h: u32) -> Option<String> {
    let crop = preview_crop_rect(scene)?;
    let (w, h) = (max_w.max(1) as f64, max_h.max(1) as f64);
    let framed = frame_crop_to_aspect(crop, w / h);
    Some(write_visible_svg(scene, crop, framed, w, h, bg))
}

fn write_escaped_xml(out: &mut String, text: &str) {
    let mut last = 0;
    for (i, &b) in text.as_bytes().iter().enumerate() {
        let rep = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            _ => continue,
        };
        if i > last {
            out.push_str(&text[last..i]);
        }
        out.push_str(rep);
        last = i + 1;
    }
    if last < text.len() {
        out.push_str(&text[last..]);
    }
}

#[cfg(test)]
pub(super) fn escape_xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    write_escaped_xml(&mut out, text);
    out
}
