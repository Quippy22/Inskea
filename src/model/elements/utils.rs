use crate::model::elements::embedded_text::{self, EmbeddedTextLayout};
use crate::model::elements::rect::MIN_DIMENSION;
use crate::model::resize::{
    resize_bbox, resize_from_handle, resize_scale_element, ResizeContext, ResizeScale,
};
use crate::model::{Color, Element, ElementData, ElementStyle, Point, Rect};
use leptos::IntoView;

/// SVG paint attributes extracted once from an [`ElementStyle`].
pub(crate) struct StrokePaint {
    pub stroke: String,
    pub fill: String,
    pub width: f64,
    pub dash: &'static str,
    pub linejoin: &'static str,
    pub opacity: f64,
}

impl StrokePaint {
    pub(crate) fn from_style(style: &ElementStyle) -> Self {
        Self {
            stroke: style.stroke_color.to_hex(),
            fill: fill_paint(&style.fill_color),
            width: style.stroke_width,
            dash: style.stroke_style.stroke_dasharray(),
            linejoin: style.edge_style.stroke_linejoin(),
            opacity: style.opacity,
        }
    }
}

/// Optional SVG rotation transform around a pivot point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SvgTransform {
    pub rotation: f64,
    pub center: Point,
}

impl SvgTransform {
    #[inline]
    pub(crate) fn new(rotation: f64, center: Point) -> Self {
        Self { rotation, center }
    }

    #[inline]
    pub(crate) fn for_data(data: &ElementData) -> Self {
        Self {
            rotation: data.rotation,
            center: data.center(),
        }
    }

    /// Format an SVG `rotate(deg cx cy)` attribute value, or `None` when unrotated.
    #[inline]
    pub(crate) fn to_attr(self) -> Option<String> {
        if self.rotation == 0.0 {
            return None;
        }
        let deg = self.rotation.to_degrees();
        Some(format!(
            "rotate({} {} {})",
            deg, self.center.x, self.center.y
        ))
    }

    /// Wrap `view` in `<g transform="rotate(...)">` when `rotation != 0.0`.
    pub(crate) fn wrap_view(self, view: leptos::View) -> leptos::View {
        match self.to_attr() {
            None => view,
            Some(transform) => leptos::view! { <g transform=transform>{view}</g> }.into_view(),
        }
    }
}

/// Attach a shape's embedded label (when present and above the LOD threshold)
/// to its already-rendered SVG view.
pub(crate) fn render_box_with_label(
    data: &ElementData,
    shape: leptos::View,
    show_label: bool,
    zoom: f64,
    layout_fn: fn(&ElementData) -> Option<EmbeddedTextLayout>,
) -> leptos::View {
    if !show_label {
        return shape;
    }
    let Some(label) = data.embedded_text.as_ref() else {
        return shape;
    };
    let Some(layout) = layout_fn(data) else {
        return shape;
    };
    if !embedded_text::should_render_label(layout.font_size, zoom) {
        return shape;
    }
    let text = embedded_text::render_label(label, &layout, data.style.opacity);
    leptos::view! { <g>{shape}{text}</g> }.into_view()
}

pub(crate) fn fill_paint(fill: &Option<Color>) -> String {
    fill.as_ref()
        .map_or_else(|| "none".to_string(), |color| color.to_hex())
}

pub(crate) fn resize_box(data: &mut ElementData, ctx: &ResizeContext) {
    if ctx.multi {
        let Some((position, size)) = resize_bbox(
            Point::new(ctx.bx, ctx.by),
            Point::new(ctx.bw, ctx.bh),
            ctx.pointer_world,
            ctx.handle,
            ctx.shift,
            ctx.alt,
        ) else {
            return;
        };
        resize_scale_element(
            data,
            ctx.orig.data(),
            ResizeScale {
                position,
                size,
                original_bounds: Rect::new(ctx.bx, ctx.by, ctx.bw, ctx.bh),
                scale_height: true,
            },
        );
    } else {
        *data = resize_from_handle(
            ctx.orig.data(),
            ctx.handle,
            ctx.pointer_world,
            ctx.shift,
            ctx.alt,
        );
    }
}

pub(crate) fn rotate_bbox(data: &mut ElementData, pivot: Point, delta: f64) {
    data.rotation += delta;
    let cx = data.world_point.x + data.width / 2.0;
    let cy = data.world_point.y + data.height / 2.0;
    let mut center = Point { x: cx, y: cy };
    center.rotate_around(pivot, delta);
    data.world_point.x = center.x - data.width / 2.0;
    data.world_point.y = center.y - data.height / 2.0;
}

/// Compute the two endpoints of a line/arrow from drag anchor and current position.
/// When `shift` is held, the endpoint angle is snapped to the nearest 45° division.
pub(crate) fn line_endpoints(anchor: Point, current: Point, shift: bool) -> (Point, Point) {
    let ax = anchor.x;
    let ay = anchor.y;
    let cx = current.x;
    let cy = current.y;
    let (mut ex, mut ey) = (cx, cy);
    if shift {
        let dx = cx - ax;
        let dy = cy - ay;
        let angle = dy.atan2(dx);
        let divisions = 8.0;
        let snapped = crate::model::elements::snap_angle(angle, divisions);
        let dist = (dx * dx + dy * dy).sqrt();
        ex = ax + dist * snapped.cos();
        ey = ay + dist * snapped.sin();
    }
    (Point { x: ax, y: ay }, Point { x: ex, y: ey })
}

pub(crate) fn scale_points(points: &mut [Point], ctx: &ResizeContext) {
    match ctx.orig {
        Element::Line(orig) => super::path::scale_points(points, ctx, &orig.points),
        Element::Freehand(orig) => super::path::scale_points(points, ctx, &orig.points),
        _ => {
            let fallback = points.to_vec();
            super::path::scale_points(points, ctx, &fallback);
        }
    }
}

/// Write a non-negative integer directly into `out` without `core::fmt` overhead.
#[inline]
pub(crate) fn write_u64_fast(out: &mut String, mut n: u64) {
    if n == 0 {
        out.push('0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut idx = buf.len();
    while n > 0 {
        idx -= 1;
        buf[idx] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    // SAFETY: `buf[idx..]` contains only ASCII digits `b'0'..=b'9'`.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[idx..]) });
}

/// Write a coordinate to a string buffer with clean, allocation-free fixed-point
/// formatting (up to 2 decimal places, trailing zeroes stripped).
#[inline]
pub(crate) fn write_coord(d: &mut String, v: f64) {
    if !v.is_finite() {
        d.push('0');
        return;
    }
    if v.abs() < 1e12 {
        let scaled = (v * 100.0).round() as i64;
        if scaled == 0 {
            d.push('0');
            return;
        }
        if scaled < 0 {
            d.push('-');
        }
        let abs = scaled.unsigned_abs();
        let whole = abs / 100;
        let frac = (abs % 100) as u8;
        write_u64_fast(d, whole);
        if frac != 0 {
            d.push('.');
            let tens = frac / 10;
            let ones = frac % 10;
            d.push((b'0' + tens) as char);
            if ones != 0 {
                d.push((b'0' + ones) as char);
            }
        }
    } else {
        use std::fmt::Write;
        let _ = write!(d, "{v}");
    }
}

/// Compute the three points `[left_wing, tip, right_wing]` for an arrowhead,
/// or `None` if `tail` and `tip` coincide.
pub(crate) fn arrowhead_points(tail: &Point, tip: &Point, sw: f64) -> Option<[Point; 3]> {
    let dx = tip.x - tail.x;
    let dy = tip.y - tail.y;
    let len = dx.hypot(dy);
    if len <= 0.0 {
        return None;
    }
    let ux = dx / len;
    let uy = dy / len;
    let head_size = (sw * 4.0).max(4.0);
    let left = Point::new(
        tip.x - ux * head_size - uy * head_size * 0.4,
        tip.y - uy * head_size + ux * head_size * 0.4,
    );
    let right = Point::new(
        tip.x - ux * head_size + uy * head_size * 0.4,
        tip.y - uy * head_size - ux * head_size * 0.4,
    );
    Some([left, *tip, right])
}

pub(crate) fn arrowhead_polyline(tail: &Point, tip: &Point, sw: f64) -> String {
    let Some([left, tip, right]) = arrowhead_points(tail, tip, sw) else {
        return String::new();
    };
    let mut out = String::with_capacity(48);
    write_coord(&mut out, left.x);
    out.push(',');
    write_coord(&mut out, left.y);
    out.push(' ');
    write_coord(&mut out, tip.x);
    out.push(',');
    write_coord(&mut out, tip.y);
    out.push(' ');
    write_coord(&mut out, right.x);
    out.push(',');
    write_coord(&mut out, right.y);
    out
}

pub(crate) fn rect_from_drag(anchor: Point, current: Point, shift: bool) -> (Point, f64, f64) {
    let ax = anchor.x;
    let ay = anchor.y;
    let cx = current.x;
    let cy = current.y;
    let mut x = ax.min(cx);
    let mut y = ay.min(cy);
    let mut w = (cx - ax).abs();
    let mut h = (cy - ay).abs();
    if shift {
        let s = w.max(h);
        w = s;
        h = s;
        if cx < ax {
            x = ax - s;
        }
        if cy < ay {
            y = ay - s;
        }
    }
    if w < MIN_DIMENSION {
        w = MIN_DIMENSION;
    }
    if h < MIN_DIMENSION {
        h = MIN_DIMENSION;
    }
    (Point { x, y }, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotate_bbox_accumulates_rotation() {
        let mut data = ElementData::new(0);
        data.world_point = Point::new(0.0, 0.0);
        data.width = 100.0;
        data.height = 50.0;
        let pivot = Point::new(50.0, 25.0); // center of element
        rotate_bbox(&mut data, pivot, std::f64::consts::FRAC_PI_2);
        assert!((data.rotation - std::f64::consts::FRAC_PI_2).abs() < 1e-10);
        // Center rotates around itself → no movement of world_point
        assert!((data.world_point.x - 0.0).abs() < 1e-10);
        assert!((data.world_point.y - 0.0).abs() < 1e-10);
    }

    #[test]
    fn line_endpoints_no_shift() {
        let (a, b) = line_endpoints(Point::new(0.0, 0.0), Point::new(10.0, 20.0), false);
        assert_eq!(a, Point::new(0.0, 0.0));
        assert_eq!(b, Point::new(10.0, 20.0));
    }

    #[test]
    fn line_endpoints_shift_snaps_45_degrees() {
        let (a, b) = line_endpoints(Point::new(0.0, 0.0), Point::new(10.0, 5.0), true);
        assert_eq!(a, Point::new(0.0, 0.0));
        // With 8 divisions, snap angle steps are 45°. (10,5) has angle ~26.6°,
        // so it snaps to 45°. The distance is sqrt(125) ≈ 11.18, so endpoint
        // should be at roughly (11.18*cos45, 11.18*sin45) ≈ (7.9, 7.9)
        assert!((b.x - 7.905694150420948).abs() < 1e-10);
        assert!((b.y - 7.905694150420948).abs() < 1e-10);
    }

    #[test]
    fn rect_from_drag_no_shift() {
        let (pt, w, h) = rect_from_drag(Point::new(0.0, 0.0), Point::new(10.0, 20.0), false);
        assert_eq!(pt, Point::new(0.0, 0.0));
        assert_eq!(w, 10.0);
        assert_eq!(h, 20.0);
    }

    #[test]
    fn rect_from_drag_shift_squares() {
        let (pt, w, h) = rect_from_drag(Point::new(0.0, 0.0), Point::new(10.0, 20.0), true);
        // max(10,20) = 20, so square of 20. Since cx > ax, x stays at 0.
        assert_eq!(pt, Point::new(0.0, 0.0));
        assert_eq!(w, 20.0);
        assert_eq!(h, 20.0);
    }

    #[test]
    fn rect_from_drag_anchor_reversed() {
        let (pt, w, h) = rect_from_drag(Point::new(10.0, 20.0), Point::new(0.0, 0.0), false);
        // Should normalize to top-left
        assert_eq!(pt, Point::new(0.0, 0.0));
        assert_eq!(w, 10.0);
        assert_eq!(h, 20.0);
    }

    #[test]
    fn write_coord_formats_integers_and_floats() {
        let mut s = String::new();
        write_coord(&mut s, 42.0);
        assert_eq!(s, "42");

        let mut s = String::new();
        write_coord(&mut s, 0.0);
        assert_eq!(s, "0");

        let mut s = String::new();
        write_coord(&mut s, 10.5);
        assert_eq!(s, "10.5");

        let mut s = String::new();
        write_coord(&mut s, 10.25);
        assert_eq!(s, "10.25");

        let mut s = String::new();
        write_coord(&mut s, 10.250000000001);
        assert_eq!(s, "10.25");
    }
}
