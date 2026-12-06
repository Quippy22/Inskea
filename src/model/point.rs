/// Precomputed 2-D rotation transform `(cos θ, sin θ)` for rotating multiple
/// points by the same angle without repeating trigonometric calls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rotation2D {
    pub cos: f64,
    pub sin: f64,
}

impl Rotation2D {
    /// Precompute cosine and sine for `radians`.
    #[inline]
    pub fn from_radians(radians: f64) -> Self {
        let (sin, cos) = radians.sin_cos();
        Self { cos, sin }
    }

    /// Inverse rotation (`-radians`) without recomputing `sin`/`cos`.
    #[cfg(test)]
    #[inline]
    pub fn inverse(self) -> Self {
        Self {
            cos: self.cos,
            sin: -self.sin,
        }
    }

    /// Return `point` rotated around `pivot`.
    #[inline]
    pub fn rotate_around(self, point: Point, pivot: Point) -> Point {
        let dx = point.x - pivot.x;
        let dy = point.y - pivot.y;
        Point::new(
            pivot.x + dx * self.cos - dy * self.sin,
            pivot.y + dx * self.sin + dy * self.cos,
        )
    }

    /// Rotate `point` in place around `pivot`.
    #[inline]
    pub fn rotate_in_place(self, point: &mut Point, pivot: Point) {
        *point = self.rotate_around(*point, pivot);
    }
}

/// A 2-D point in world space.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Point {
    /// Horizontal coordinate (positive right).
    pub x: f64,
    /// Vertical coordinate (positive down).
    pub y: f64,
}

impl Point {
    /// Create a new `Point` at `(x, y)`.
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Set both coordinates at once.
    pub fn set(&mut self, x: f64, y: f64) {
        self.x = x;
        self.y = y;
    }

    /// Translate this point by `dx` horizontally and `dy` vertically.
    pub fn offset(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
    }

    /// Rotate this point around `other` by `delta` radians.
    #[inline]
    pub fn rotate_around(&mut self, other: Self, delta: f64) {
        if delta == 0.0 {
            return;
        }
        Rotation2D::from_radians(delta).rotate_in_place(self, other);
    }

    /// Squared minimum distance from `p` to the line segment `a`–`b`.
    #[inline]
    pub fn dist_sq_to_segment(p: Point, a: Point, b: Point) -> f64 {
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len2 = dx * dx + dy * dy;
        if len2 == 0.0 {
            let ex = p.x - a.x;
            let ey = p.y - a.y;
            return ex * ex + ey * ey;
        }
        let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
        let ex = p.x - (a.x + t * dx);
        let ey = p.y - (a.y + t * dy);
        ex * ex + ey * ey
    }

    /// Minimum distance from `p` to the line segment `a`–`b`.
    #[inline]
    pub fn dist_to_segment(p: Point, a: Point, b: Point) -> f64 {
        Self::dist_sq_to_segment(p, a, b).sqrt()
    }

    /// Un-rotate a point into the local frame of an element with the given bounding-box
    /// center and rotation, returning the un-rotated point.
    #[inline]
    pub fn unrotate(point: Point, cx: f64, cy: f64, rotation: f64) -> Point {
        if rotation == 0.0 {
            return point;
        }
        Rotation2D::from_radians(-rotation).rotate_around(point, Point::new(cx, cy))
    }
}

impl From<(f64, f64)> for Point {
    fn from((x, y): (f64, f64)) -> Self {
        Self::new(x, y)
    }
}

impl Default for Point {
    fn default() -> Self {
        Self::new(0.0, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dist_to_segment_horizontal() {
        let p = Point::new(5.0, 10.0);
        let a = Point::new(0.0, 0.0);
        let b = Point::new(20.0, 0.0);
        let d = Point::dist_to_segment(p, a, b);
        assert!((d - 10.0).abs() < 1e-10);
    }

    #[test]
    fn unrotate_90_degrees() {
        let result = Point::unrotate(Point::new(10.0, 0.0), 0.0, 0.0, std::f64::consts::FRAC_PI_2);
        assert!((result.x - 0.0).abs() < 1e-10);
        assert!((result.y - -10.0).abs() < 1e-10);
    }

    #[test]
    fn rotation2d_inverse_round_trips_point() {
        let pivot = Point::new(12.5, -4.0);
        let orig = Point::new(40.0, 22.0);
        let rot = Rotation2D::from_radians(0.73);
        let turned = rot.rotate_around(orig, pivot);
        let back = rot.inverse().rotate_around(turned, pivot);
        assert!((back.x - orig.x).abs() < 1e-12);
        assert!((back.y - orig.y).abs() < 1e-12);
    }
}
