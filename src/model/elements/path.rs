use crate::model::elements::utils::write_coord;
use crate::model::resize::{resize_bbox, ResizeContext};
use crate::model::{Point, Rect};

/// How a set of path points should be interpreted when rendering.
///
/// This is a whole-shape toggle — every segment in the path follows the
/// same curve rule. There are no per-point tangent handles or corner-vs-
/// smooth modes (those would be a materially larger feature).
#[derive(Clone, Copy, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum CurveMode {
    /// Render as straight line segments (a polyline).
    #[default]
    Straight,
    /// Render as a smooth Catmull-Rom spline converted to cubic Beziers,
    /// passing exactly through every point.
    Curved,
}

/// Build an SVG path `d` attribute string from a list of points.
///
/// * 0 points → empty string.
/// * 1 point → `M x,y` (a point with no path).
/// * 2 points → `M...L...` regardless of `mode` (a two-point Catmull-Rom
///   curve has no interior curvature, and the Bezier formula would produce
///   degenerate control points).
/// * 3+ points in `Straight` mode → `M x,y` followed by `L x,y` per point.
/// * 3+ points in `Curved` mode → Catmull-Rom-to-Bezier conversion.
pub fn path_d(points: &[Point], mode: CurveMode) -> String {
    let n = points.len();
    if n == 0 {
        return String::new();
    }
    if n == 1 {
        let mut d = String::with_capacity(20);
        d.push('M');
        write_coord(&mut d, points[0].x);
        d.push(' ');
        write_coord(&mut d, points[0].y);
        return d;
    }

    // For 2 points, both modes reduce to a single straight segment.
    if n == 2 || mode == CurveMode::Straight {
        let mut d = String::with_capacity(n * 20);
        d.push('M');
        write_coord(&mut d, points[0].x);
        d.push(' ');
        write_coord(&mut d, points[0].y);
        for p in &points[1..] {
            d.push_str(" L");
            write_coord(&mut d, p.x);
            d.push(' ');
            write_coord(&mut d, p.y);
        }
        return d;
    }

    let mut d = String::with_capacity(n * 32);
    d.push('M');
    write_coord(&mut d, points[0].x);
    d.push(' ');
    write_coord(&mut d, points[0].y);
    for i in 0..n - 1 {
        let Some((_, b1, b2, p1)) = segment_cubic_bezier(points, i) else {
            continue;
        };
        d.push_str(" C");
        write_coord(&mut d, b1.x);
        d.push(' ');
        write_coord(&mut d, b1.y);
        d.push(' ');
        write_coord(&mut d, b2.x);
        d.push(' ');
        write_coord(&mut d, b2.y);
        d.push(' ');
        write_coord(&mut d, p1.x);
        d.push(' ');
        write_coord(&mut d, p1.y);
    }
    d
}

/// Return the four cubic-Bezier control points for segment `i` (between
/// `points[i]` and `points[i+1]`) of a Catmull-Rom spline.
///
/// Returns `None` when `i` is out of range.
pub(crate) fn segment_cubic_bezier(
    points: &[Point],
    i: usize,
) -> Option<(Point, Point, Point, Point)> {
    if i >= points.len().saturating_sub(1) {
        return None;
    }
    let p0 = &points[i];
    let p3 = &points[i + 1];
    let p_before = if i == 0 { &points[0] } else { &points[i - 1] };
    let p_after = if i + 2 >= points.len() {
        &points[points.len() - 1]
    } else {
        &points[i + 2]
    };

    let b1 = Point {
        x: p0.x + (p3.x - p_before.x) / 6.0,
        y: p0.y + (p3.y - p_before.y) / 6.0,
    };
    let b2 = Point {
        x: p3.x - (p_after.x - p0.x) / 6.0,
        y: p3.y - (p_after.y - p0.y) / 6.0,
    };

    Some((*p0, b1, b2, *p3))
}

/// Evaluate a cubic Bezier at parameter `t` (0.0 – 1.0).
pub fn eval_cubic_bezier(p0: &Point, p1: &Point, p2: &Point, p3: &Point, t: f64) -> Point {
    let t2 = t * t;
    let t3 = t2 * t;
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let mt3 = mt2 * mt;
    Point {
        x: mt3 * p0.x + 3.0 * mt2 * t * p1.x + 3.0 * mt * t2 * p2.x + t3 * p3.x,
        y: mt3 * p0.y + 3.0 * mt2 * t * p1.y + 3.0 * mt * t2 * p2.y + t3 * p3.y,
    }
}

/// Test a query point against a cubic Bezier curve by subdividing it into
/// `subdivisions` straight-line segments. Rejects early using the control-point
/// convex hull AABB before subdividing.
fn hit_test_cubic_bezier(
    p0: &Point,
    p1: &Point,
    p2: &Point,
    p3: &Point,
    q: (f64, f64),
    tolerance: f64,
    tol_sq: f64,
    subdivisions: usize,
) -> bool {
    let (qx, qy) = q;
    let min_x = p0.x.min(p1.x).min(p2.x).min(p3.x) - tolerance;
    let max_x = p0.x.max(p1.x).max(p2.x).max(p3.x) + tolerance;
    if qx < min_x || qx > max_x {
        return false;
    }
    let min_y = p0.y.min(p1.y).min(p2.y).min(p3.y) - tolerance;
    let max_y = p0.y.max(p1.y).max(p2.y).max(p3.y) + tolerance;
    if qy < min_y || qy > max_y {
        return false;
    }

    let qp = Point::new(qx, qy);
    let mut prev = *p0;
    let inv = 1.0 / subdivisions as f64;
    for i in 1..=subdivisions {
        let cur = if i == subdivisions {
            *p3
        } else {
            eval_cubic_bezier(p0, p1, p2, p3, i as f64 * inv)
        };
        if Point::dist_sq_to_segment(qp, prev, cur) <= tol_sq {
            return true;
        }
        prev = cur;
    }
    false
}

/// Hit-test a point against a (possibly curved) path.
///
/// Checks distance to each point first, then checks segments (straight line
/// in `Straight` mode; subdivided Bezier in `Curved` mode).
pub fn hit_test_path(points: &[Point], mode: CurveMode, point: (f64, f64), tolerance: f64) -> bool {
    let (px, py) = point;
    if points.is_empty() {
        return false;
    }
    let tol_sq = tolerance * tolerance;
    for p in points {
        let dx = px - p.x;
        let dy = py - p.y;
        if dx * dx + dy * dy <= tol_sq {
            return true;
        }
    }
    let qp = Point::new(px, py);
    if points.len() <= 2 || mode == CurveMode::Straight {
        for pair in points.windows(2) {
            if Point::dist_sq_to_segment(qp, pair[0], pair[1]) <= tol_sq {
                return true;
            }
        }
    } else {
        for i in 0..points.len() - 1 {
            if let Some((p0, p1, p2, p3)) = segment_cubic_bezier(points, i) {
                if hit_test_cubic_bezier(&p0, &p1, &p2, &p3, point, tolerance, tol_sq, 12) {
                    return true;
                }
            }
        }
    }
    false
}

/// Return the position along a path segment at t = 0.5 for ghost-midpoint
/// placement. In `Straight` mode this is the linear midpoint; in `Curved`
/// mode it is the midpoint of the cubic Bezier.
pub fn segment_midpoint(points: &[Point], mode: CurveMode, i: usize) -> Option<(f64, f64)> {
    if i >= points.len().saturating_sub(1) {
        return None;
    }
    if points.len() <= 2 || mode == CurveMode::Straight {
        Some((
            (points[i].x + points[i + 1].x) / 2.0,
            (points[i].y + points[i + 1].y) / 2.0,
        ))
    } else {
        let (p0, p1, p2, p3) = segment_cubic_bezier(points, i)?;
        let mid = eval_cubic_bezier(&p0, &p1, &p2, &p3, 0.5);
        Some((mid.x, mid.y))
    }
}

pub fn bounds_of_points(points: &[Point]) -> Rect {
    let Some(first) = points.first() else {
        return Rect::new(0.0, 0.0, 0.0, 0.0);
    };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (first.x, first.y, first.x, first.y);
    for point in &points[1..] {
        min_x = min_x.min(point.x);
        min_y = min_y.min(point.y);
        max_x = max_x.max(point.x);
        max_y = max_y.max(point.y);
    }
    let w = (max_x - min_x).max(1.0);
    let h = (max_y - min_y).max(1.0);
    Rect::new(min_x, min_y, w, h)
}

/// Scale all points using the same affine bounding-box transform as the
/// existing resize logic.
///
/// `orig` is the pre-drag point slice (from the undo snapshot) —
/// each output point position = `(orig_point - bx) * sx + nx`.
pub fn scale_points(points: &mut [Point], ctx: &ResizeContext, orig: &[Point]) {
    use crate::model::resize::MIN_ELEMENT_SIZE;
    let rctx = ctx;
    let (pos, size) = match resize_bbox(
        Point::new(rctx.bx, rctx.by),
        Point::new(rctx.bw, rctx.bh),
        rctx.pointer_world,
        rctx.handle,
        rctx.shift,
        rctx.alt,
    ) {
        Some(v) => v,
        None => return,
    };
    let obw = rctx.bw.max(MIN_ELEMENT_SIZE);
    let obh = rctx.bh.max(MIN_ELEMENT_SIZE);
    let sx = size.x / obw;
    let sy = size.y / obh;
    for (p, op) in points.iter_mut().zip(orig.iter()) {
        p.set((op.x - rctx.bx) * sx + pos.x, (op.y - rctx.by) * sy + pos.y);
    }
}

/// Rotate every point around the pivot `(cx, cy)` by `delta` radians.
pub fn rotate_points(points: &mut [Point], cx: f64, cy: f64, delta: f64) {
    if delta == 0.0 || points.is_empty() {
        return;
    }
    let pivot = Point::new(cx, cy);
    let rot = crate::model::Rotation2D::from_radians(delta);
    for p in points {
        rot.rotate_in_place(p, pivot);
    }
}

/// Offset (translate) every point by `(dx, dy)`.
pub fn offset_points(points: &mut [Point], dx: f64, dy: f64) {
    for p in points {
        p.offset(dx, dy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Point;

    #[test]
    fn path_d_empty() {
        assert_eq!(path_d(&[], CurveMode::Straight), "");
        assert_eq!(path_d(&[], CurveMode::Curved), "");
    }

    #[test]
    fn path_d_single_point() {
        let pts = [Point { x: 10.0, y: 20.0 }];
        assert_eq!(path_d(&pts, CurveMode::Straight), "M10 20");
        assert_eq!(path_d(&pts, CurveMode::Curved), "M10 20");
    }

    #[test]
    fn path_d_two_points_straight() {
        let pts = [Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 100.0 }];
        assert_eq!(path_d(&pts, CurveMode::Straight), "M0 0 L100 100");
    }

    #[test]
    fn path_d_two_points_curved_reduces_to_straight() {
        let pts = [Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 100.0 }];
        // 2-point Catmull-Rom has no interior curvature; should emit M...L...
        assert_eq!(path_d(&pts, CurveMode::Curved), "M0 0 L100 100");
    }

    #[test]
    fn path_d_three_points_straight() {
        let pts = [
            Point { x: 0.0, y: 0.0 },
            Point { x: 50.0, y: 100.0 },
            Point { x: 100.0, y: 0.0 },
        ];
        assert_eq!(path_d(&pts, CurveMode::Straight), "M0 0 L50 100 L100 0");
    }

    #[test]
    fn path_d_three_points_curved() {
        // Points: (0,0), (50,100), (100,0)
        let pts = [
            Point { x: 0.0, y: 0.0 },
            Point { x: 50.0, y: 100.0 },
            Point { x: 100.0, y: 0.0 },
        ];
        let d = path_d(&pts, CurveMode::Curved);
        // Check it starts correctly and contains the expected segments
        assert!(d.starts_with("M0 0 C"));
        assert!(d.contains("C"));
        // Verify the string has two cubic bezier segments (two 'C' commands)
        let c_count = d.matches("C").count();
        assert_eq!(c_count, 2, "expected 2 cubic bezier segments, got: {d}");
    }

    #[test]
    fn bounds_of_points_works() {
        let pts = [
            Point { x: -10.0, y: -20.0 },
            Point { x: 30.0, y: 40.0 },
            Point { x: 5.0, y: 5.0 },
        ];
        let rect = bounds_of_points(&pts);
        assert_eq!(rect.x, -10.0);
        assert_eq!(rect.y, -20.0);
        assert_eq!(rect.w, 40.0);
        assert_eq!(rect.h, 60.0);
    }

    #[test]
    fn bounds_of_points_empty() {
        assert_eq!(bounds_of_points(&[]), Rect::new(0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn hit_test_path_hits_point() {
        let pts = [Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 100.0 }];
        assert!(hit_test_path(&pts, CurveMode::Straight, (0.0, 0.0), 5.0));
        // On the line with generous tolerance
        assert!(hit_test_path(&pts, CurveMode::Straight, (50.0, 50.0), 5.0));
        // Off the line by ~2.8 units, tolerance 1.0 — should miss
        assert!(!hit_test_path(&pts, CurveMode::Straight, (50.0, 54.0), 1.0));
    }

    #[test]
    fn offset_points_works() {
        let mut pts = [Point { x: 1.0, y: 2.0 }, Point { x: 3.0, y: 4.0 }];
        offset_points(&mut pts, 10.0, 20.0);
        assert_eq!(pts[0].x, 11.0);
        assert_eq!(pts[0].y, 22.0);
        assert_eq!(pts[1].x, 13.0);
        assert_eq!(pts[1].y, 24.0);
    }

    #[test]
    fn rotate_points_works() {
        let mut pts = [Point { x: 1.0, y: 0.0 }, Point { x: 0.0, y: 1.0 }];
        rotate_points(&mut pts, 0.0, 0.0, std::f64::consts::FRAC_PI_2);
        assert!((pts[0].x - 0.0).abs() < 1e-10);
        assert!((pts[0].y - 1.0).abs() < 1e-10);
        assert!((pts[1].x + 1.0).abs() < 1e-10);
        assert!((pts[1].y - 0.0).abs() < 1e-10);
    }
}
