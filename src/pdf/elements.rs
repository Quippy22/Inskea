use super::page_builder::{helvetica_text_width, jpeg_dimensions, PageBuilder};
use super::svg_path::render_svg_path;
use super::{px_to_pt, PdfImage};
use crate::model::elements::chart::{Chart, ChartSceneGraph};
use crate::model::elements::embedded_text;
use crate::model::elements::path::segment_cubic_bezier;
use crate::model::elements::text::{MIN_FONT_SIZE, TEXT_ASCENT_RATIO};
use crate::model::elements::utils::arrowhead_points;
use crate::model::elements::{CurveMode, EdgeStyle, Element, ElementStyle};
use crate::model::Color;
use std::io::Write;

fn apply_stroke_setup(b: &mut PageBuilder, style: &ElementStyle) {
    b.set_opacity(style.opacity);
    b.set_stroke_style(style.stroke_style);
    b.set_edge_style(style.edge_style);
    b.write_line_width(px_to_pt(style.stroke_width));
    b.set_stroke_color(style.stroke_color);
}

pub(super) fn render_element(el: &Element, b: &mut PageBuilder) {
    match el {
        Element::Rectangle(r) => {
            let cx = r.data.world_point.x + r.data.width / 2.0;
            let cy = r.data.world_point.y + r.data.height / 2.0;
            b.push_rotation(cx, cy, r.data.rotation);
            apply_stroke_setup(b, &r.data.style);

            let roundness = match r.data.style.edge_style {
                EdgeStyle::Rounded => r.data.style.roundness,
                EdgeStyle::Sharp => 0.0,
            };
            b.render_rect_path(
                r.data.world_point.x,
                r.data.world_point.y,
                r.data.width,
                r.data.height,
                roundness,
            );

            if let Some(fill) = r.data.style.fill_color {
                b.set_fill_color(fill);
                let _ = write!(b.out, "B\n");
            } else {
                let _ = write!(b.out, "S\n");
            }
            b.pop_rotation(r.data.rotation);
        }
        Element::Ellipse(e) => {
            let cx = e.data.world_point.x + e.data.width / 2.0;
            let cy = e.data.world_point.y + e.data.height / 2.0;
            b.push_rotation(cx, cy, e.data.rotation);
            apply_stroke_setup(b, &e.data.style);

            b.render_ellipse_path(cx, cy, e.data.width / 2.0, e.data.height / 2.0);

            if let Some(fill) = e.data.style.fill_color {
                b.set_fill_color(fill);
                let _ = write!(b.out, "B\n");
            } else {
                let _ = write!(b.out, "S\n");
            }
            b.pop_rotation(e.data.rotation);
        }
        Element::Line(l) => {
            apply_stroke_setup(b, &l.data.style);

            let n = l.points.len();
            if n >= 2 {
                let _ = write!(
                    b.out,
                    "{:.2} {:.2} m\n",
                    b.map_x(l.points[0].x),
                    b.map_y(l.points[0].y)
                );
                if n == 2 || l.line_style.curve_mode == CurveMode::Straight {
                    for p in &l.points[1..] {
                        let _ = write!(b.out, "{:.2} {:.2} l\n", b.map_x(p.x), b.map_y(p.y));
                    }
                } else {
                    for i in 0..n - 1 {
                        if let Some((_, b1, b2, p1)) = segment_cubic_bezier(&l.points, i) {
                            let _ = write!(
                                b.out,
                                "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
                                b.map_x(b1.x),
                                b.map_y(b1.y),
                                b.map_x(b2.x),
                                b.map_y(b2.y),
                                b.map_x(p1.x),
                                b.map_y(p1.y)
                            );
                        }
                    }
                }
                let _ = write!(b.out, "S\n");

                let raw_sw = l.data.style.stroke_width;
                if l.line_style.has_start_arrowhead {
                    if let Some(pts) = arrowhead_points(&l.points[1], &l.points[0], raw_sw) {
                        b.render_polyline_points(&pts);
                    }
                }
                if l.line_style.has_end_arrowhead {
                    if let Some(pts) = arrowhead_points(&l.points[n - 2], &l.points[n - 1], raw_sw)
                    {
                        b.render_polyline_points(&pts);
                    }
                }
            }
        }
        Element::Connector(c) => {
            apply_stroke_setup(b, &c.data.style);

            let d = c.path_d();
            if !d.is_empty() {
                render_svg_path(&d, b.view, &mut b.out);
                let _ = write!(b.out, "S\n");
            }

            let raw_sw = c.data.style.stroke_width;
            let (start_arrow, end_arrow) = c.arrowhead_points(raw_sw);
            for pts in [start_arrow, end_arrow].into_iter().flatten() {
                b.render_polyline_points(&pts);
            }
        }
        Element::Text(t) => {
            let cx = t.data.world_point.x + t.data.width / 2.0;
            let cy = t.data.world_point.y + t.data.height / 2.0;
            b.push_rotation(cx, cy, t.data.rotation);
            b.set_opacity(t.data.style.opacity);

            let fs = t.data.style.font_size.max(MIN_FONT_SIZE);
            let fs_pt = px_to_pt(fs);
            b.set_fill_color(t.data.style.stroke_color);

            let base_y0 = t.data.world_point.y + fs * TEXT_ASCENT_RATIO;
            for (i, line) in t.wrapped.lines.iter().enumerate() {
                let y_screen = base_y0 + i as f64 * (fs * 1.2);
                let y_pt = b.map_y(y_screen);
                let line_w = helvetica_text_width(line, fs_pt);

                let x_pt = match t.align {
                    crate::model::TextAlign::Left => b.map_x(t.data.world_point.x),
                    crate::model::TextAlign::Center => {
                        b.map_x(t.data.world_point.x + t.data.width / 2.0) - line_w / 2.0
                    }
                    crate::model::TextAlign::Right => {
                        b.map_x(t.data.world_point.x + t.data.width) - line_w
                    }
                };

                b.render_text_line("/F1", fs_pt, x_pt, y_pt, line);
            }

            b.pop_rotation(t.data.rotation);
        }
        Element::Freehand(f) => {
            apply_stroke_setup(b, &f.data.style);
            let pts = &f.points;
            let n = pts.len();
            if n == 0 {
                // empty
            } else {
                let x0 = b.map_x(pts[0].x);
                let y0 = b.map_y(pts[0].y);
                b.write_moveto(x0, y0);
                if n == 2 {
                    let x1 = b.map_x(pts[1].x);
                    let y1 = b.map_y(pts[1].y);
                    b.write_lineto(x1, y1);
                } else if n >= 3 {
                    let mut cur_x = (pts[0].x + pts[1].x) * 0.5;
                    let mut cur_y = (pts[0].y + pts[1].y) * 0.5;
                    let mx0 = b.map_x(cur_x);
                    let my0 = b.map_y(cur_y);
                    b.write_lineto(mx0, my0);
                    for i in 1..n - 1 {
                        let cp = pts[i];
                        let end_x = (cp.x + pts[i + 1].x) * 0.5;
                        let end_y = (cp.y + pts[i + 1].y) * 0.5;
                        let c1x = b.map_x(cur_x + (2.0 / 3.0) * (cp.x - cur_x));
                        let c1y = b.map_y(cur_y + (2.0 / 3.0) * (cp.y - cur_y));
                        let c2x = b.map_x(end_x + (2.0 / 3.0) * (cp.x - end_x));
                        let c2y = b.map_y(end_y + (2.0 / 3.0) * (cp.y - end_y));
                        let ex = b.map_x(end_x);
                        let ey = b.map_y(end_y);
                        b.write_curveto(c1x, c1y, c2x, c2y, ex, ey);
                        cur_x = end_x;
                        cur_y = end_y;
                    }
                    let lx = b.map_x(pts[n - 1].x);
                    let ly = b.map_y(pts[n - 1].y);
                    b.write_lineto(lx, ly);
                }
                b.out.extend_from_slice(b"S\n");
            }
        }
        Element::Image(i) => {
            let cx = i.data.world_point.x + i.data.width / 2.0;
            let cy = i.data.world_point.y + i.data.height / 2.0;
            b.push_rotation(cx, cy, i.data.rotation);
            b.set_opacity(i.data.style.opacity);

            let x_pt = b.map_x(i.data.world_point.x);
            let y_pt = b.map_y(i.data.world_point.y + i.data.height);
            let w_pt = px_to_pt(i.data.width);
            let h_pt = px_to_pt(i.data.height);

            let decoded_jpeg = i
                .src
                .strip_prefix("data:image/jpeg;base64,")
                .or_else(|| i.src.strip_prefix("data:image/jpg;base64,"))
                .and_then(|b64| {
                    base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64.trim())
                        .ok()
                })
                .and_then(|bytes| jpeg_dimensions(&bytes).map(|dims| (bytes, dims)));

            if let Some((bytes, (w_px, h_px))) = decoded_jpeg {
                let img_id = b.images.len() + 1;
                b.images.push(PdfImage {
                    id: img_id,
                    width: w_px,
                    height: h_px,
                    jpeg_data: bytes,
                });
                if let Some(crop) = i.active_crop() {
                    let vis = crate::model::Rect::new(
                        i.data.world_point.x,
                        i.data.world_point.y,
                        i.data.width,
                        i.data.height,
                    );
                    let full = crop.full_image_rect(vis);
                    let full_x_pt = b.map_x(full.x);
                    let full_y_pt = b.map_y(full.y + full.h);
                    let full_w_pt = px_to_pt(full.w);
                    let full_h_pt = px_to_pt(full.h);
                    let _ = write!(
                        b.out,
                        "q\n{:.2} {:.2} {:.2} {:.2} re W n\n{:.2} 0 0 {:.2} {:.2} {:.2} cm\n/Im{} Do\nQ\n",
                        x_pt, y_pt, w_pt, h_pt, full_w_pt, full_h_pt, full_x_pt, full_y_pt, img_id
                    );
                } else {
                    let _ = write!(
                        b.out,
                        "q\n{:.2} 0 0 {:.2} {:.2} {:.2} cm\n/Im{} Do\nQ\n",
                        w_pt, h_pt, x_pt, y_pt, img_id
                    );
                }
            } else {
                // Non-JPEG or corrupt image placeholder box
                let _ = write!(
                    b.out,
                    "[] 0 d\n0.8 0.8 0.8 RG\n1.0 w\n{:.2} {:.2} {:.2} {:.2} re\nS\n",
                    x_pt, y_pt, w_pt, h_pt
                );
            }

            b.pop_rotation(i.data.rotation);
        }
        Element::Chart(c) => render_chart(c, b),
        Element::Frame(f) => {
            if let Some(fill) = f.data.style.fill_color {
                b.set_opacity(f.data.style.opacity);
                b.set_fill_color(fill);
                b.render_rect_path(
                    f.data.world_point.x,
                    f.data.world_point.y,
                    f.data.width,
                    f.data.height,
                    0.0,
                );
                let _ = write!(b.out, "f\n");
            }
        }
    }

    render_embedded_text(el, b);
}

fn render_embedded_text(el: &Element, b: &mut PageBuilder) {
    let data = el.data();
    let Some(label) = data.embedded_text.as_ref() else {
        return;
    };
    let Some(layout) = embedded_text::layout_for_element(el) else {
        return;
    };

    b.push_rotation(layout.center.x, layout.center.y, layout.rotation);

    // For path hosts (Line / Connector), mask the stroke behind the label with the page background.
    if layout.path_bounds.is_some() && layout.mask_width > 0.0 {
        b.set_opacity(1.0);
        b.set_fill_color(b.bg_color);
        let pad_y = 2.0;
        b.render_rect_path(
            layout.center.x - layout.mask_width / 2.0,
            layout.center.y - layout.height / 2.0 - pad_y,
            layout.mask_width,
            layout.height + pad_y * 2.0,
            0.0,
        );
        let _ = write!(b.out, "f\n");
    }

    b.set_opacity(data.style.opacity);
    b.set_fill_color(label.color);

    let fs = layout.font_size;
    let fs_pt = px_to_pt(fs);
    let baseline0 = layout.center.y - layout.height / 2.0 + fs * TEXT_ASCENT_RATIO;
    let cx_pt = b.map_x(layout.center.x);

    for (i, line) in layout.lines.iter().enumerate() {
        let y_pt = b.map_y(baseline0 + i as f64 * (fs * 1.2));
        let line_w = helvetica_text_width(line, fs_pt);
        b.render_text_line("/F1", fs_pt, cx_pt - line_w / 2.0, y_pt, line);
    }

    b.pop_rotation(layout.rotation);
}

fn render_chart(c: &Chart, b: &mut PageBuilder) {
    let cx = c.data.world_point.x + c.data.width / 2.0;
    let cy = c.data.world_point.y + c.data.height / 2.0;
    let chart_op = c.data.style.opacity;
    b.push_rotation(cx, cy, c.data.rotation);
    b.set_edge_style(c.data.style.edge_style);
    b.set_opacity(chart_op);

    let sg: ChartSceneGraph = c.scene_graph();

    let render_chart_rect = |b: &mut PageBuilder,
                             x: f64,
                             y: f64,
                             w: f64,
                             h: f64,
                             rx: f64,
                             fill: &str,
                             fill_opacity: f64,
                             stroke: &str,
                             stroke_width: f64,
                             stroke_dasharray: &str| {
        b.set_dasharray(stroke_dasharray);
        if let Some(fill_color) = Color::try_new(fill) {
            b.set_fill_color(fill_color);
        }
        let fill_op = fill_opacity * chart_op;
        if stroke_width > 0.0 {
            if let Some(stroke_color) = Color::try_new(stroke) {
                b.set_stroke_color(stroke_color);
            }
            let _ = write!(b.out, "{:.2} w\n", px_to_pt(stroke_width));
            if (fill_opacity - 1.0).abs() > 1e-3 {
                b.set_opacity(fill_op);
                b.render_rect_path(x, y, w, h, rx);
                let _ = write!(b.out, "f\n");

                b.set_opacity(chart_op);
                b.render_rect_path(x, y, w, h, rx);
                let _ = write!(b.out, "S\n");
            } else {
                b.set_opacity(chart_op);
                b.render_rect_path(x, y, w, h, rx);
                let _ = write!(b.out, "B\n");
            }
        } else {
            b.set_opacity(fill_op);
            b.render_rect_path(x, y, w, h, rx);
            let _ = write!(b.out, "f\n");
        }
    };

    // Card background
    if let Some(ref r) = sg.card {
        render_chart_rect(
            b,
            r.x,
            r.y,
            r.w,
            r.h,
            r.rx,
            &r.fill,
            r.fill_opacity,
            &r.stroke,
            r.stroke_width,
            r.stroke_dasharray,
        );
    }

    // Lines
    for l in sg.lines {
        b.set_opacity(l.opacity * chart_op);
        if let Some(stroke) = Color::try_new(&l.stroke) {
            b.set_stroke_color(stroke);
        }
        let _ = write!(b.out, "{:.2} w\n", px_to_pt(l.stroke_width));
        b.set_dasharray(l.stroke_dasharray);
        let _ = write!(
            b.out,
            "{:.2} {:.2} m\n{:.2} {:.2} l\nS\n",
            b.map_x(l.x1),
            b.map_y(l.y1),
            b.map_x(l.x2),
            b.map_y(l.y2)
        );
    }

    // Rects (bars)
    for r in &sg.rects {
        render_chart_rect(
            b,
            r.x,
            r.y,
            r.w,
            r.h,
            r.rx,
            &r.fill,
            r.fill_opacity,
            &r.stroke,
            r.stroke_width,
            r.stroke_dasharray,
        );
    }

    // Paths (area fills, lines, donut slices)
    for p in sg.paths {
        let has_fill = p.fill != "none" && !p.fill.is_empty();
        let has_stroke = p.stroke != "none" && !p.stroke.is_empty() && p.stroke_width > 0.0;

        if has_fill && has_stroke {
            if let Some(fill) = Color::try_new(&p.fill) {
                b.set_fill_color(fill);
            }
            if let Some(stroke) = Color::try_new(&p.stroke) {
                b.set_stroke_color(stroke);
            }
            let _ = write!(b.out, "{:.2} w\n", px_to_pt(p.stroke_width));
            b.set_dasharray(p.stroke_dasharray);

            if (p.fill_opacity - 1.0).abs() > 1e-3 {
                b.set_opacity(p.fill_opacity * chart_op);
                render_svg_path(&p.d, b.view, &mut b.out);
                let _ = write!(b.out, "f\n");

                b.set_opacity(chart_op);
                render_svg_path(&p.d, b.view, &mut b.out);
                let _ = write!(b.out, "S\n");
            } else {
                b.set_opacity(chart_op);
                render_svg_path(&p.d, b.view, &mut b.out);
                let _ = write!(b.out, "B\n");
            }
        } else if has_fill {
            b.set_opacity(p.fill_opacity * chart_op);
            if let Some(fill) = Color::try_new(&p.fill) {
                b.set_fill_color(fill);
            }
            render_svg_path(&p.d, b.view, &mut b.out);
            let _ = write!(b.out, "f\n");
        } else if has_stroke {
            b.set_opacity(chart_op);
            if let Some(stroke) = Color::try_new(&p.stroke) {
                b.set_stroke_color(stroke);
            }
            let _ = write!(b.out, "{:.2} w\n", px_to_pt(p.stroke_width));
            b.set_dasharray(p.stroke_dasharray);
            render_svg_path(&p.d, b.view, &mut b.out);
            let _ = write!(b.out, "S\n");
        }
    }

    // Circles (scatter/line points, legend dots)
    for ci in sg.circles {
        b.set_opacity(chart_op);
        b.set_dasharray("");
        if let Some(fill) = Color::try_new(&ci.fill) {
            b.set_fill_color(fill);
        }
        let has_stroke = ci.stroke != "none" && ci.stroke_width > 0.0;
        if has_stroke {
            if let Some(stroke) = Color::try_new(&ci.stroke) {
                b.set_stroke_color(stroke);
            }
            let _ = write!(b.out, "{:.2} w\n", px_to_pt(ci.stroke_width));
        }
        b.render_ellipse_path(ci.cx, ci.cy, ci.r, ci.r);
        if has_stroke {
            let _ = write!(b.out, "B\n");
        } else {
            let _ = write!(b.out, "f\n");
        }
    }

    // Texts (labels, titles, values)
    for t in sg.texts {
        b.set_opacity(t.opacity * chart_op);
        if let Some(color) = Color::try_new(&t.fill) {
            b.set_fill_color(color);
        }
        let fs_pt = px_to_pt(t.font_size);
        let text_w = helvetica_text_width(&t.text, fs_pt);
        let x_pt = match t.anchor {
            "middle" => b.map_x(t.x) - text_w / 2.0,
            "end" => b.map_x(t.x) - text_w,
            _ => b.map_x(t.x),
        };
        let y_pt = b.map_y(t.y);
        let font = if t.bold { "/F2" } else { "/F1" };
        b.render_text_line(font, fs_pt, x_pt, y_pt, &t.text);
    }

    b.pop_rotation(c.data.rotation);
}
