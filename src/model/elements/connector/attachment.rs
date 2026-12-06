use super::*;

/// The 3×3 grid of attachable points on a shape.
///
/// Rectangles and images use the corners, edge midpoints, and centre of their
/// box. Ellipses use points on the outline at the same compass directions, so
/// a connector never floats away from the curve. Text uses its glyph box.
pub fn connection_points(element: &Element) -> Option<[Point; CONNECTION_POINT_COUNT]> {
    let bounds = match element {
        Element::Rectangle(_)
        | Element::Ellipse(_)
        | Element::Image(_)
        | Element::Chart(_)
        | Element::Frame(_) => element.bounds(),
        Element::Text(text) => text.visual_bounds(),
        Element::Line(_) | Element::Freehand(_) | Element::Connector(_) => return None,
    };
    let pivot = element.bounds().center();
    let rotation = element.data().rotation;
    let rot = (rotation != 0.0).then(|| crate::model::Rotation2D::from_radians(rotation));
    let is_ellipse = matches!(element, Element::Ellipse(_));
    let center = bounds.center();
    let (rx, ry) = (bounds.w / 2.0, bounds.h / 2.0);
    let mut points = [Point::new(0.0, 0.0); CONNECTION_POINT_COUNT];

    for row in 0..3 {
        for col in 0..3 {
            let index = row * 3 + col;
            let fx = col as f64 / 2.0;
            let fy = row as f64 / 2.0;
            let mut point = if is_ellipse && index != 4 {
                let dx = fx * 2.0 - 1.0;
                let dy = fy * 2.0 - 1.0;
                let len = dx.hypot(dy);
                Point::new(center.x + rx * dx / len, center.y + ry * dy / len)
            } else {
                Point::new(bounds.x + bounds.w * fx, bounds.y + bounds.h * fy)
            };
            if let Some(rot) = rot {
                rot.rotate_in_place(&mut point, pivot);
            }
            points[index] = point;
        }
    }
    Some(points)
}

/// All attachable points on an element: the 3×3 grid (`0..9`), plus for a
/// [`Chart`] each data item's interactive anchor at `9 + item_index`.
pub fn all_connection_points(element: &Element) -> Option<Vec<Point>> {
    let base = connection_points(element)?;
    let mut points = base.to_vec();
    if let Element::Chart(chart) = element {
        for (_, pt) in chart.value_handles() {
            points.push(pt);
        }
    }
    Some(points)
}

/// Resolve one stored binding to a world-space point.
pub fn binding_point(element: &Element, binding: ConnectionEnd) -> Option<Point> {
    let idx = binding.index();
    if idx < CONNECTION_POINT_COUNT {
        connection_points(element).and_then(|points| points.get(idx).copied())
    } else if let Element::Chart(chart) = element {
        let handle_idx = idx - CONNECTION_POINT_COUNT;
        chart
            .value_handles()
            .into_iter()
            .find_map(|(i, pt)| (i == handle_idx).then_some(pt))
    } else {
        None
    }
}

/// Nearest connection point within `threshold` world units.
#[cfg(test)]
pub fn nearest_connection_point(
    elements: &[Element],
    point: Point,
    threshold: f64,
    exclude: Option<ElementId>,
) -> Option<(Point, ConnectionEnd)> {
    let mut best: Option<(f64, Point, ConnectionEnd)> = None;
    for element in elements {
        let id = element.id();
        if exclude == Some(id) {
            continue;
        }
        let Some(points) = all_connection_points(element) else {
            continue;
        };
        for (index, candidate) in points.iter().enumerate() {
            let distance = (candidate.x - point.x).hypot(candidate.y - point.y);
            if distance > threshold {
                continue;
            }
            let closer = best
                .as_ref()
                .is_none_or(|(best_distance, _, _)| distance < *best_distance);
            if closer {
                best = Some((distance, *candidate, ConnectionEnd::new(id, index)));
            }
        }
    }
    best.map(|(_, point, end)| (point, end))
}
