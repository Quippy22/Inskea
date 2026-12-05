use super::*;

impl Connector {
    /// Outward normal for a 3×3 shape connection point (`0..CONNECTION_POINT_COUNT`).
    /// The centre and non-grid bindings (such as chart data points) have no direction.
    pub(super) fn connection_normal(binding: ConnectionEnd) -> Option<Point> {
        let index = binding.index();
        if index >= CONNECTION_POINT_COUNT {
            return None;
        }
        let x = (index % 3) as f64 - 1.0;
        let y = (index / 3) as f64 - 1.0;
        let len = x.hypot(y);
        (len > 0.0).then(|| Point::new(x / len, y / len))
    }

    /// Which side a curve bows to when neither connection point dictates one.
    /// The arc leans vertically toward the target: a shape below bows the route
    /// down, one above bows it up. Level routes pick the upper side, so a shape
    /// crossing the source's height flips the arc instead of keeping the same
    /// orientation.
    fn fallback_curve_side(dx: f64, dy: f64) -> f64 {
        if dy > 1e-9 {
            1.0
        } else if dy < -1e-9 || dx >= 0.0 {
            -1.0
        } else {
            1.0
        }
    }

    /// Signed control offset of the curve, as a fraction of the chord length.
    /// An explicit drag wins; otherwise the side follows the connection points
    /// (both on top bows above, both on the right bows right, and so on) and
    /// falls back to the direction the target sits in.
    fn curve_fraction(&self) -> f64 {
        let (Some(a), Some(b)) = (self.first(), self.last()) else {
            return 0.0;
        };
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = dx.hypot(dy);
        if len <= 1e-9 {
            return 0.0;
        }
        if let Some(fraction) = self.curve_bend {
            return fraction;
        }
        let (nx, ny) = (-dy / len, dx / len);
        let normal_projection = match (
            self.start_binding.and_then(Self::connection_normal),
            self.end_binding.and_then(Self::connection_normal),
        ) {
            (Some(start), Some(end)) => Some((start.x + end.x) * nx + (start.y + end.y) * ny),
            (Some(start), None) => Some(start.x * nx + start.y * ny),
            (None, Some(end)) => Some(end.x * nx + end.y * ny),
            (None, None) => None,
        };
        let side = match normal_projection {
            Some(projection) if projection.abs() > 0.15 => projection.signum(),
            _ => Self::fallback_curve_side(dx, dy),
        };
        // Keep short connectors visibly bowed and long ones from ballooning.
        side * (len * 0.24).clamp(18.0, 110.0) / len
    }

    /// Control point of the bowed curve. The bow is proportional to the
    /// endpoint distance so short connectors stay gentle and long ones do not
    /// collapse into straight lines.
    fn curve_control(&self) -> Option<Point> {
        let a = self.first()?;
        let b = self.last()?;
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len = dx.hypot(dy);
        let mid = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        if len <= 1e-9 {
            return Some(mid);
        }
        let offset = self.curve_fraction() * len;
        let (nx, ny) = (-dy / len, dx / len);
        Some(Point::new(mid.x + nx * offset, mid.y + ny * offset))
    }

    /// Point halfway along a plain two-point curve, where the curvature handle
    /// sits. Connectors with interior points expose those dots instead.
    pub fn curve_handle(&self) -> Option<Point> {
        if self.variant != ConnectorVariant::Curved || self.points.len() != 2 {
            return None;
        }
        let (a, b) = (self.first()?, self.last()?);
        let control = self.curve_control()?;
        Some(Point::new(
            (a.x + 2.0 * control.x + b.x) / 4.0,
            (a.y + 2.0 * control.y + b.y) / 4.0,
        ))
    }

    /// Set the bow so the curve's halfway point lands on `point`.
    pub fn set_curve_bend(&mut self, point: Point) {
        let (Some(a), Some(b)) = (self.first(), self.last()) else {
            return;
        };
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = dx.hypot(dy);
        if len <= 1e-9 {
            return;
        }
        let mid = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        let (nx, ny) = (-dy / len, dx / len);
        let away = (point.x - mid.x) * nx + (point.y - mid.y) * ny;
        self.curve_bend = Some((2.0 * away / len).clamp(-1.5, 1.5));
    }

    /// Midpoints of the sections the elbow actually draws, paired with the
    /// section index a drag refers to.
    pub(super) fn elbow_handles(&self) -> Vec<(usize, Point)> {
        if self.variant != ConnectorVariant::Straight {
            return Vec::new();
        }
        let route = self.elbow_route();
        route
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y) > 1e-6)
            .map(|(index, pair)| {
                (
                    index,
                    Point::new((pair[0].x + pair[1].x) / 2.0, (pair[0].y + pair[1].y) / 2.0),
                )
            })
            .collect()
    }

    /// Reshape the elbow so the dragged `section` follows `world`.
    ///
    /// The route is rebuilt from `base`, the connector as it was when the drag
    /// started, so repeated moves never compound. Interior sections slide
    /// sideways; the sections next to an endpoint grow a step instead, which
    /// keeps the port stub straight. Runs that line up within
    /// [`ELBOW_MERGE_MARGIN`] snap together and collapse back to one bend.
    pub fn drag_elbow_section(&mut self, base: &Connector, section: usize, world: Point) {
        let (Some(a), Some(b)) = (base.first(), base.last()) else {
            return;
        };
        let angle = base.elbow_angle;
        let (local_a, local_b, local_world) = if angle == 0.0 {
            (a, b, world)
        } else {
            (
                Point::new(0.0, 0.0),
                Self::rotate_vec(Point::new(b.x - a.x, b.y - a.y), -angle),
                Self::rotate_vec(Point::new(world.x - a.x, world.y - a.y), -angle),
            )
        };
        let route = base.elbow_route_local(local_a, local_b);
        let count = route.len().saturating_sub(1);
        if count == 0 || section >= count {
            return;
        }
        let start = route[section];
        let end = route[section + 1];
        let horizontal = (start.y - end.y).abs() <= (start.x - end.x).abs();
        let mut level = if horizontal {
            local_world.y
        } else {
            local_world.x
        };
        if let Some(snapped) = Self::nearest_run_level(&route, horizontal, level) {
            level = snapped;
        }

        let shaped = if section > 0 && section + 1 < count {
            // An interior run moves sideways: both of its ends shift, while the
            // perpendicular neighbours just change length.
            let shift = level - if horizontal { start.y } else { start.x };
            let mut shaped = route.clone();
            if horizontal {
                shaped[section].y += shift;
                shaped[section + 1].y += shift;
            } else {
                shaped[section].x += shift;
                shaped[section + 1].x += shift;
            }
            shaped
        } else if section == 0 {
            let (stub, corner, run_end) =
                Self::elbow_step(start, end, local_world, horizontal, level);
            let mut shaped = vec![start, stub, corner, run_end];
            shaped.extend_from_slice(&route[1..]);
            shaped
        } else {
            let (stub, corner, run_end) =
                Self::elbow_step(end, start, local_world, horizontal, level);
            let mut shaped = route[..count].to_vec();
            shaped.extend_from_slice(&[run_end, corner, stub, end]);
            shaped
        };

        let shaped = Self::normalize_route(shaped);
        if shaped == route {
            self.elbow_bends = base.elbow_bends.clone();
            self.elbow_split = base.elbow_split;
            return;
        }
        let (denom_x, denom_y) = Self::elbow_denominators(local_a, local_b);
        self.elbow_bends = shaped[1..shaped.len().saturating_sub(1)]
            .iter()
            .map(|p| Point::new((p.x - local_a.x) / denom_x, (p.y - local_a.y) / denom_y))
            .collect();
        self.elbow_split = None;
    }

    /// Two corners that turn a tip-side stub into a run at `level`, plus the
    /// point where that run meets the rest of the route. `tip` is the connector
    /// endpoint and `inner` the other end of the grabbed section.
    fn elbow_step(
        tip: Point,
        inner: Point,
        world: Point,
        horizontal: bool,
        level: f64,
    ) -> (Point, Point, Point) {
        let (along, inward) = if horizontal {
            (
                (world.x - tip.x) * (inner.x - tip.x).signum(),
                (inner.x - tip.x).signum(),
            )
        } else {
            (
                (world.y - tip.y) * (inner.y - tip.y).signum(),
                (inner.y - tip.y).signum(),
            )
        };
        let along = along.max(1.0);
        let stub = if horizontal {
            Point::new(tip.x + inward * along, tip.y)
        } else {
            Point::new(tip.x, tip.y + inward * along)
        };
        let corner = if horizontal {
            Point::new(stub.x, level)
        } else {
            Point::new(level, stub.y)
        };
        let run_end = if horizontal {
            Point::new(inner.x, level)
        } else {
            Point::new(level, inner.y)
        };
        (stub, corner, run_end)
    }

    /// Closest run level to `level` within the merge margin, if any.
    fn nearest_run_level(route: &[Point], horizontal: bool, level: f64) -> Option<f64> {
        route
            .iter()
            .map(|p| if horizontal { p.y } else { p.x })
            .filter(|candidate| (candidate - level).abs() <= ELBOW_MERGE_MARGIN)
            .min_by(|a, b| (a - level).abs().total_cmp(&(b - level).abs()))
    }

    /// Drop duplicate points and any point that only continues a straight run.
    /// Reversals collapse too, so a step dragged back onto its neighbour melts
    /// away instead of leaving a doubled-back stub.
    fn normalize_route(mut route: Vec<Point>) -> Vec<Point> {
        loop {
            let before = route.len();
            route.dedup_by(|a, b| Self::same_point(*a, *b));
            let mut i = 1;
            while i + 1 < route.len() {
                let (prev, current, next) = (route[i - 1], route[i], route[i + 1]);
                let collinear = (Self::near(prev.x, current.x) && Self::near(current.x, next.x))
                    || (Self::near(prev.y, current.y) && Self::near(current.y, next.y));
                if collinear {
                    route.remove(i);
                } else {
                    i += 1;
                }
            }
            if route.len() == before {
                break;
            }
        }
        route
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn same_point(a: Point, b: Point) -> bool {
        Self::near(a.x, b.x) && Self::near(a.y, b.y)
    }

    /// Scale factors that turn a stored bend fraction back into world offsets.
    /// A zero-length axis falls back to the span of the other axis so bends
    /// keep their spread when the endpoints line up.
    fn elbow_denominators(a: Point, b: Point) -> (f64, f64) {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let span = dx.abs().max(dy.abs()).max(1e-9);
        (
            if dx.abs() > 1e-9 { dx } else { span },
            if dy.abs() > 1e-9 { dy } else { span },
        )
    }

    /// Handles the overlay shows for this variant, paired with what dragging
    /// them changes.
    pub fn route_handles(&self) -> Vec<(RouteHandle, Point)> {
        match self.variant {
            ConnectorVariant::Curved => self
                .curve_handle()
                .map(|point| (RouteHandle::Curve, point))
                .into_iter()
                .collect(),
            ConnectorVariant::Straight => self
                .elbow_handles()
                .into_iter()
                .map(|(index, point)| (RouteHandle::Elbow(index), point))
                .collect(),
            ConnectorVariant::Direct => Vec::new(),
        }
    }

    /// Sample the curve for hit testing and bounds.
    fn sample_quadratic(&self, count: usize) -> Vec<Point> {
        let (Some(a), Some(b)) = (self.first(), self.last()) else {
            return Vec::new();
        };
        let control = self.curve_control().unwrap_or(a);
        (0..=count)
            .map(|i| {
                let t = i as f64 / count as f64;
                let mt = 1.0 - t;
                Point::new(
                    mt * mt * a.x + 2.0 * mt * t * control.x + t * t * b.x,
                    mt * mt * a.y + 2.0 * mt * t * control.y + t * t * b.y,
                )
            })
            .collect()
    }

    /// Rotate a vector around the origin by `angle` radians.
    fn rotate_vec(v: Point, angle: f64) -> Point {
        let mut out = v;
        out.rotate_around(Point::new(0.0, 0.0), angle);
        out
    }

    /// Orthogonal elbow route in the connector's local (axis-aligned) frame.
    fn elbow_route_local(&self, a: Point, b: Point) -> Vec<Point> {
        if self.elbow_bends.is_empty() {
            if (a.x - b.x).abs() < 1e-9 || (a.y - b.y).abs() < 1e-9 {
                return vec![a, b];
            }
            let fraction = self.elbow_split.unwrap_or(0.5).clamp(0.08, 0.92);
            if (b.x - a.x).abs() + 1e-9 >= (b.y - a.y).abs() {
                let mx = a.x + (b.x - a.x) * fraction;
                return vec![a, Point::new(mx, a.y), Point::new(mx, b.y), b];
            }
            let my = a.y + (b.y - a.y) * fraction;
            return vec![a, Point::new(a.x, my), Point::new(b.x, my), b];
        }
        let (denom_x, denom_y) = Self::elbow_denominators(a, b);
        let mut route = Vec::with_capacity(self.elbow_bends.len() + 2);
        route.push(a);
        route.extend(
            self.elbow_bends
                .iter()
                .map(|f| Point::new(a.x + f.x * denom_x, a.y + f.y * denom_y)),
        );
        route.push(b);
        route
    }

    /// Orthogonal elbow route between the first and last point, rotated by
    /// `self.elbow_angle` so elbows spin rigidly with a rotated selection.
    fn elbow_route(&self) -> Vec<Point> {
        let (Some(a), Some(b)) = (self.first(), self.last()) else {
            return Vec::new();
        };
        if self.elbow_angle == 0.0 {
            return self.elbow_route_local(a, b);
        }
        let origin = Point::new(0.0, 0.0);
        let local_b = Self::rotate_vec(Point::new(b.x - a.x, b.y - a.y), -self.elbow_angle);
        let mut route = self.elbow_route_local(origin, local_b);
        let last = route.len().saturating_sub(1);
        for (i, point) in route.iter_mut().enumerate() {
            if i == 0 {
                *point = a;
            } else if i == last {
                *point = b;
            } else {
                let world = Self::rotate_vec(*point, self.elbow_angle);
                *point = Point::new(a.x + world.x, a.y + world.y);
            }
        }
        route
    }

    /// Borrow or compute the polyline approximation of the rendered route.
    /// Direct connectors borrow `self.points` without allocating.
    pub(super) fn route_cow(&self) -> std::borrow::Cow<'_, [Point]> {
        match self.variant {
            ConnectorVariant::Direct => std::borrow::Cow::Borrowed(&self.points),
            ConnectorVariant::Curved | ConnectorVariant::Straight => {
                std::borrow::Cow::Owned(self.route_points())
            }
        }
    }

    /// A polyline approximation of the rendered route.
    pub fn route_points(&self) -> Vec<Point> {
        match self.variant {
            ConnectorVariant::Direct => self.points.to_vec(),
            ConnectorVariant::Curved => {
                if self.points.len() <= 2 {
                    self.sample_quadratic(20)
                } else {
                    // Extra bends follow the same Catmull-Rom curve the
                    // renderer draws.
                    let mut route = Vec::new();
                    for i in 0..self.points.len().saturating_sub(1) {
                        let Some((p0, p1, p2, p3)) = segment_cubic_bezier(&self.points, i) else {
                            continue;
                        };
                        for step in 0..8 {
                            route.push(eval_cubic_bezier(&p0, &p1, &p2, &p3, step as f64 / 8.0));
                        }
                    }
                    if let Some(last) = self.last() {
                        route.push(last);
                    }
                    route
                }
            }
            ConnectorVariant::Straight => self.elbow_route(),
        }
    }

    /// SVG path data for this connector, reusing an already computed route when
    /// available so elbow routes are not rebuilt twice.
    pub(super) fn path_d_for_route(&self, route: Option<&[Point]>) -> String {
        match self.variant {
            ConnectorVariant::Direct => path_d(&self.points, CurveMode::Straight),
            ConnectorVariant::Curved if self.points.len() <= 2 => {
                let (Some(a), Some(b), Some(control)) =
                    (self.first(), self.last(), self.curve_control())
                else {
                    return String::new();
                };
                let mut d = String::with_capacity(48);
                d.push('M');
                write_coord(&mut d, a.x);
                d.push(' ');
                write_coord(&mut d, a.y);
                d.push_str(" Q");
                write_coord(&mut d, control.x);
                d.push(' ');
                write_coord(&mut d, control.y);
                d.push(' ');
                write_coord(&mut d, b.x);
                d.push(' ');
                write_coord(&mut d, b.y);
                d
            }
            ConnectorVariant::Curved => path_d(&self.points, CurveMode::Curved),
            ConnectorVariant::Straight => match route {
                Some(route) => path_d(route, CurveMode::Straight),
                None => path_d(&self.elbow_route(), CurveMode::Straight),
            },
        }
    }

    /// SVG path data for this connector.
    pub fn path_d(&self) -> String {
        self.path_d_for_route(None)
    }

    /// Arrowhead point triplets `[left_wing, tip, right_wing]` for the start and end of the route.
    pub fn arrowhead_points(&self, sw: f64) -> (Option<[Point; 3]>, Option<[Point; 3]>) {
        if !self.line_style.has_start_arrowhead && !self.line_style.has_end_arrowhead {
            return (None, None);
        }
        let route = self.route_points();
        let start =
            self.line_style
                .has_start_arrowhead
                .then(|| {
                    route.get(1).zip(route.first()).and_then(|(tail, tip)| {
                        super::super::utils::arrowhead_points(tail, tip, sw)
                    })
                })
                .flatten();
        let end = self
            .line_style
            .has_end_arrowhead
            .then(|| {
                route
                    .len()
                    .checked_sub(2)
                    .and_then(|index| route.get(index))
                    .zip(route.last())
                    .and_then(|(tail, tip)| super::super::utils::arrowhead_points(tail, tip, sw))
            })
            .flatten();
        (start, end)
    }

    /// Arrowhead polylines for the start and end of the route.
    pub fn arrowheads(&self, sw: f64) -> (Option<String>, Option<String>) {
        if !self.line_style.has_start_arrowhead && !self.line_style.has_end_arrowhead {
            return (None, None);
        }
        let route = self.route_points();
        self.arrowheads_for_route(&route, sw)
    }

    /// Arrowhead polylines given an already evaluated route polyline.
    pub fn arrowheads_for_route(
        &self,
        route: &[Point],
        sw: f64,
    ) -> (Option<String>, Option<String>) {
        let start = self
            .line_style
            .has_start_arrowhead
            .then(|| {
                route
                    .get(1)
                    .zip(route.first())
                    .map(|(tail, tip)| arrowhead_polyline(tail, tip, sw))
            })
            .flatten();
        let end = self
            .line_style
            .has_end_arrowhead
            .then(|| {
                route
                    .len()
                    .checked_sub(2)
                    .and_then(|index| route.get(index))
                    .zip(route.last())
                    .map(|(tail, tip)| arrowhead_polyline(tail, tip, sw))
            })
            .flatten();
        (start, end)
    }
}
