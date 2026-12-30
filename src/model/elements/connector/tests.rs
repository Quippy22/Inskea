use super::*;
use crate::model::elements::ellipse::Ellipse;
use crate::model::elements::rect::Rectangle;

fn rect(id: ElementId, x: f64, y: f64, w: f64, h: f64) -> Element {
    Element::Rectangle(Rectangle {
        data: ElementData {
            id,
            world_point: Point::new(x, y),
            width: w,
            height: h,
            ..ElementData::new(id)
        },
    })
}

fn connector(a: Point, b: Point) -> Connector {
    Connector::new(a, b, Color::new(Color::WHITE), ConnectorVariant::default())
}

#[test]
fn connection_grid_covers_corners_edges_and_centre() {
    let points = connection_points(&rect(1, 0.0, 0.0, 100.0, 50.0)).unwrap();
    assert_eq!(points[0], Point::new(0.0, 0.0));
    assert_eq!(points[1], Point::new(50.0, 0.0));
    assert_eq!(points[2], Point::new(100.0, 0.0));
    assert_eq!(points[3], Point::new(0.0, 25.0));
    assert_eq!(points[4], Point::new(50.0, 25.0));
    assert_eq!(points[8], Point::new(100.0, 50.0));
}

#[test]
fn ellipse_points_sit_on_the_outline() {
    let element = Element::Ellipse(Ellipse {
        data: ElementData {
            id: 1,
            world_point: Point::new(0.0, 0.0),
            width: 200.0,
            height: 100.0,
            ..ElementData::new(1)
        },
    });
    let points = connection_points(&element).unwrap();
    // Diagonal point uses the ellipse's radius, not the box corner.
    assert!((points[8].x - (100.0 + 100.0 / 2f64.sqrt())).abs() < 1e-9);
    assert!((points[8].y - (50.0 + 50.0 / 2f64.sqrt())).abs() < 1e-9);
}

#[test]
fn connection_points_follow_rotation() {
    let mut element = rect(1, 0.0, 0.0, 100.0, 100.0);
    element.data_mut().rotation = std::f64::consts::FRAC_PI_2;
    let points = connection_points(&element).unwrap();
    // The top-left corner swings around the centre to the top-right.
    assert!((points[0].x - 100.0).abs() < 1e-9);
    assert!((points[0].y - 0.0).abs() < 1e-9);
}

#[test]
fn nearest_connection_prefers_the_closest_point() {
    let elements = vec![rect(1, 0.0, 0.0, 100.0, 100.0)];
    let (point, end) =
        nearest_connection_point(&elements, Point::new(48.0, 4.0), 10.0, None).unwrap();
    assert_eq!(end, ConnectionEnd::new(1, 1));
    assert_eq!(point, Point::new(50.0, 0.0));
}

/// The panel calls the plain line "Direct" and the elbow "Straight", but
/// older files stored those names for the opposite routes. Both spellings
/// must keep resolving to the route they were saved with.
#[test]
fn legacy_variant_names_keep_their_route() {
    let line: ConnectorVariant = serde_json::from_str("\"Straight\"").unwrap();
    let elbow: ConnectorVariant = serde_json::from_str("\"Direct\"").unwrap();
    assert_eq!(line, ConnectorVariant::Direct);
    assert_eq!(elbow, ConnectorVariant::Straight);
    assert_eq!(serde_json::to_string(&line).unwrap(), "\"Straight\"");
    assert_eq!(serde_json::to_string(&elbow).unwrap(), "\"Direct\"");

    let connector = Connector {
        variant: line,
        ..connector(Point::new(0.0, 0.0), Point::new(100.0, 100.0))
    };
    assert_eq!(connector.path_d().matches(" L").count(), 1);
}

#[test]
fn elbow_route_has_two_elbows() {
    let connector = Connector {
        variant: ConnectorVariant::Straight,
        ..connector(Point::new(0.0, 0.0), Point::new(100.0, 100.0))
    };
    assert_eq!(connector.route_points().len(), 4);
    assert_eq!(connector.path_d().matches(" L").count(), 3);
}

#[test]
fn curved_route_bows_away_from_the_chord() {
    let connector = Connector {
        variant: ConnectorVariant::Curved,
        ..connector(Point::new(0.0, 0.0), Point::new(100.0, 0.0))
    };
    let route = connector.route_points();
    let mid = route[route.len() / 2];
    assert!(mid.y.abs() > 1.0, "curve should leave the straight chord");
}

fn curved(a: Point, b: Point) -> Connector {
    Connector {
        variant: ConnectorVariant::Curved,
        ..connector(a, b)
    }
}

/// Signed distance from the chord to the curve's halfway point, positive on
/// the same side as the chord's left normal.
fn bow_side(connector: &Connector) -> f64 {
    let a = connector.first().unwrap();
    let b = connector.last().unwrap();
    let handle = connector.curve_handle().unwrap();
    let len = (b.x - a.x).hypot(b.y - a.y);
    let (nx, ny) = (-(b.y - a.y) / len, (b.x - a.x) / len);
    let (mx, my) = ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    (handle.x - mx) * nx + (handle.y - my) * ny
}

#[test]
fn curve_leans_to_the_side_the_target_sits_on() {
    let level = curved(Point::new(0.0, 0.0), Point::new(400.0, 0.0));
    let below = curved(Point::new(0.0, 0.0), Point::new(60.0, 200.0));
    let above = curved(Point::new(0.0, 0.0), Point::new(60.0, -200.0));
    assert!(bow_side(&level) < -10.0, "a level route bows up");
    assert!(
        bow_side(&below) > 10.0,
        "a target below should sag the arc down"
    );
    assert!(
        bow_side(&above) < -10.0,
        "a target above should lift the arc up"
    );
}

#[test]
fn curve_bows_toward_the_shared_connection_side() {
    let mut connector = curved(Point::new(0.0, 0.0), Point::new(100.0, 0.0));
    connector.start_binding = Some(ConnectionEnd::new(1, 1));
    connector.end_binding = Some(ConnectionEnd::new(2, 1));
    assert!(connector.curve_handle().unwrap().y < 0.0);

    connector.start_binding = Some(ConnectionEnd::new(1, 7));
    connector.end_binding = Some(ConnectionEnd::new(2, 7));
    assert!(connector.curve_handle().unwrap().y > 0.0);
}

#[test]
fn dragging_the_curve_handle_reverses_the_bow() {
    let mut connector = curved(Point::new(0.0, 0.0), Point::new(100.0, 0.0));
    assert!(connector.curve_handle().unwrap().y < 0.0);

    connector.set_curve_bend(Point::new(50.0, 30.0));
    let handle = connector.curve_handle().unwrap();
    assert!((handle.x - 50.0).abs() < 1e-9);
    assert!((handle.y - 30.0).abs() < 1e-9);
    assert_eq!(connector.curve_bend, Some(0.6));
    assert!(connector.path_d().contains('Q'));
}

fn elbow(a: Point, b: Point) -> Connector {
    Connector {
        variant: ConnectorVariant::Straight,
        ..connector(a, b)
    }
}

#[test]
fn elbow_handles_sit_on_every_section() {
    let connector = elbow(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
    let handles: Vec<Point> = connector
        .elbow_handles()
        .into_iter()
        .map(|(_, point)| point)
        .collect();
    assert_eq!(
        handles,
        vec![
            Point::new(25.0, 0.0),
            Point::new(50.0, 50.0),
            Point::new(75.0, 100.0),
        ]
    );
}

#[test]
fn dragging_the_middle_section_slides_the_bend() {
    let mut connector = elbow(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
    let base = connector.clone();
    connector.drag_elbow_section(&base, 1, Point::new(20.0, 50.0));
    let route = connector.route_points();
    assert_eq!(route[1], Point::new(20.0, 0.0));
    assert_eq!(route[2], Point::new(20.0, 100.0));
    assert_eq!(connector.elbow_handles().len(), 3);
}

#[test]
fn dragging_an_end_section_grows_a_step() {
    let mut connector = elbow(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
    let base = connector.clone();
    connector.drag_elbow_section(&base, 0, Point::new(25.0, 40.0));
    let route = connector.route_points();
    assert_eq!(
        route,
        vec![
            Point::new(0.0, 0.0),
            Point::new(25.0, 0.0),
            Point::new(25.0, 40.0),
            Point::new(50.0, 40.0),
            Point::new(50.0, 100.0),
            Point::new(100.0, 100.0),
        ]
    );
    assert!(route
        .windows(2)
        .all(|pair| pair[0].x == pair[1].x || pair[0].y == pair[1].y));
}

#[test]
fn dragging_the_last_section_mirrors_the_step() {
    let mut connector = elbow(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
    let base = connector.clone();
    connector.drag_elbow_section(&base, 2, Point::new(75.0, 60.0));
    let route = connector.route_points();
    assert_eq!(
        route,
        vec![
            Point::new(0.0, 0.0),
            Point::new(50.0, 0.0),
            Point::new(50.0, 60.0),
            Point::new(75.0, 60.0),
            Point::new(75.0, 100.0),
            Point::new(100.0, 100.0),
        ]
    );
}

#[test]
fn a_step_dragged_back_merges_into_one_bend() {
    let mut connector = elbow(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
    let base = connector.clone();
    // Level `2.0` is within the merge margin of the first run's level, so
    // the step disappears and the plain two-bend route comes back.
    connector.drag_elbow_section(&base, 0, Point::new(25.0, 2.0));
    assert_eq!(connector.route_points(), base.route_points());
    assert!(connector.elbow_bends.is_empty());

    // Dropping it onto the far run's level merges the detour into a single
    // bend instead of leaving two parallel runs side by side.
    connector.drag_elbow_section(&base, 0, Point::new(25.0, 98.0));
    let route = connector.route_points();
    assert_eq!(
        route,
        vec![
            Point::new(0.0, 0.0),
            Point::new(25.0, 0.0),
            Point::new(25.0, 100.0),
            Point::new(100.0, 100.0),
        ]
    );
}

#[test]
fn shaped_bends_follow_moved_endpoints() {
    let mut connector = elbow(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
    let base = connector.clone();
    connector.drag_elbow_section(&base, 0, Point::new(25.0, 40.0));

    connector.points[0] = Point::new(0.0, 20.0);
    connector.points[1] = Point::new(120.0, 120.0);
    let route = connector.route_points();
    assert_eq!(route.first(), Some(&Point::new(0.0, 20.0)));
    assert_eq!(route.last(), Some(&Point::new(120.0, 120.0)));
    assert!(route
        .windows(2)
        .all(|pair| pair[0].x == pair[1].x || pair[0].y == pair[1].y));
    assert!(route.len() > 4, "the hand-shaped step should survive");
}

#[test]
fn aligned_interior_runs_merge_into_one_bend() {
    let mut connector = elbow(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
    let base = connector.clone();
    connector.drag_elbow_section(&base, 0, Point::new(25.0, 40.0));
    assert_eq!(connector.elbow_handles().len(), 5);

    // Slide the step's run back onto the first run's level. Within the
    // margin it snaps, the two runs merge, and the route is the plain
    // two-bend elbow again with one handle in the middle.
    let stepped = connector.clone();
    connector.drag_elbow_section(&stepped, 2, Point::new(37.5, 0.5));
    assert_eq!(connector.route_points(), base.route_points());
    let handles = connector.elbow_handles();
    assert_eq!(handles.len(), 3);
    assert_eq!(handles[1], (1, Point::new(50.0, 50.0)));
}

#[test]
fn direct_routes_offer_no_extra_handles() {
    let mut connector = connector(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
    assert!(connector.route_handles().is_empty());
    connector.variant = ConnectorVariant::Curved;
    assert_eq!(connector.route_handles().len(), 1);
    connector.variant = ConnectorVariant::Straight;
    assert_eq!(connector.route_handles().len(), 3);
}

#[test]
fn dragged_bound_endpoint_stays_put() {
    let mut connector = connector(Point::new(10.0, 10.0), Point::new(100.0, 100.0));
    connector.start_binding = Some(ConnectionEnd::new(7, 1));
    connector.offset(50.0, 50.0);
    assert_eq!(connector.points[0], Point::new(10.0, 10.0));
    assert_eq!(connector.points[1], Point::new(150.0, 150.0));
}

#[test]
fn rotating_elbow_spins_every_route_point_around_the_pivot() {
    let pivot = Point::new(50.0, 50.0);
    let delta = std::f64::consts::FRAC_PI_3;

    // Default two-bend elbow
    let mut plain = elbow(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
    let before = plain.route_points();
    plain.rotate_around(pivot, delta);
    let after = plain.route_points();
    assert_eq!(after.len(), before.len());
    for (orig, rotated) in before.iter().zip(after.iter()) {
        let mut expected = *orig;
        expected.rotate_around(pivot, delta);
        assert!((rotated.x - expected.x).abs() < 1e-9);
        assert!((rotated.y - expected.y).abs() < 1e-9);
    }

    // Hand-shaped multi-bend elbow whose endpoints start horizontally aligned
    let mut shaped = elbow(Point::new(0.0, 50.0), Point::new(200.0, 50.0));
    let base = shaped.clone();
    shaped.drag_elbow_section(&base, 0, Point::new(80.0, 10.0));
    let before = shaped.route_points();
    assert!(before.len() > 4);
    shaped.rotate_around(pivot, delta);
    let after = shaped.route_points();
    assert_eq!(after.len(), before.len());
    for (orig, rotated) in before.iter().zip(after.iter()) {
        let mut expected = *orig;
        expected.rotate_around(pivot, delta);
        assert!((rotated.x - expected.x).abs() < 1e-9);
        assert!((rotated.y - expected.y).abs() < 1e-9);
    }
}

#[test]
fn dragging_a_rotated_elbow_section_reshapes_in_the_rotated_frame() {
    let pivot = Point::new(50.0, 50.0);
    let delta = std::f64::consts::FRAC_PI_2;
    let mut rotated = elbow(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
    rotated.rotate_around(pivot, delta);

    let base = rotated.clone();
    // Drag the middle section (originally vertical at x=50, now horizontal at y=50)
    // from y=50 to y=20 in world space.
    rotated.drag_elbow_section(&base, 1, Point::new(50.0, 20.0));
    let route = rotated.route_points();
    assert_eq!(route.len(), 4);
    assert!((route[1].x - 100.0).abs() < 1e-9);
    assert!((route[1].y - 20.0).abs() < 1e-9);
    assert!((route[2].x - 0.0).abs() < 1e-9);
    assert!((route[2].y - 20.0).abs() < 1e-9);
}

#[test]
fn connection_normal_returns_none_for_chart_data_point_bindings() {
    // 3x3 perimeter bindings have unit normals; centre (4) has none.
    assert!(Connector::connection_normal(ConnectionEnd::new(1, 1)).is_some());
    assert!(Connector::connection_normal(ConnectionEnd::new(1, 4)).is_none());

    // Chart data-point bindings start at CONNECTION_POINT_COUNT (9) and must not
    // synthesize bogus grid normals.
    for idx in CONNECTION_POINT_COUNT..(CONNECTION_POINT_COUNT + 6) {
        assert_eq!(
            Connector::connection_normal(ConnectionEnd::new(1, idx)),
            None,
            "binding index {idx} should have no connection normal"
        );
    }

    // A curved connector bound to chart data points falls back to the unbound default bow.
    let unbound = curved(Point::new(0.0, 0.0), Point::new(200.0, 0.0));
    let mut chart_bound = unbound.clone();
    chart_bound.start_binding = Some(ConnectionEnd::new(1, CONNECTION_POINT_COUNT));
    chart_bound.end_binding = Some(ConnectionEnd::new(2, CONNECTION_POINT_COUNT + 1));
    assert_eq!(chart_bound.curve_handle(), unbound.curve_handle());
}

#[test]
fn connector_label_position_moves_center_and_expands_bounds_and_hit_test() {
    use crate::model::elements::embedded_text::layout_for_element;
    use crate::model::elements::text::EmbeddedText;

    let mut conn = connector(Point::new(0.0, 0.0), Point::new(400.0, 0.0));
    let mut label = EmbeddedText::new(Color::new(Color::WHITE), 20.0, 400.0, 400.0);
    label.wrapped.set_raw("Approved");
    conn.data.embedded_text = Some(Box::new(label));

    let mid_layout = layout_for_element(&Element::Connector(Box::new(conn.clone()))).unwrap();
    assert!((mid_layout.center.x - 200.0).abs() < 1e-6);

    conn.label_position = 0.2;
    let start_layout = layout_for_element(&Element::Connector(Box::new(conn.clone()))).unwrap();
    assert!((start_layout.center.x - 80.0).abs() < 1e-6);

    // Bounds must include the label's vertical height above/below the horizontal line.
    let bounds = conn.bounds();
    assert!(bounds.h > 10.0, "bounds should encompass label height");
    // Clicking on the upper portion of the label hits the connector.
    assert!(conn.hit_test(Point::new(80.0, -8.0), 1.0));
}

#[test]
fn connector_label_font_size_stays_constant_when_connector_stretches_or_shrinks() {
    use crate::model::elements::embedded_text::layout_for_element;
    use crate::model::elements::text::EmbeddedText;

    let mut conn = connector(Point::new(0.0, 0.0), Point::new(200.0, 0.0));
    let mut label = EmbeddedText::new(Color::new(Color::WHITE), 16.0, 200.0, 200.0);
    label.wrapped.set_raw("HTTP request");
    conn.data.embedded_text = Some(Box::new(label));

    let base = layout_for_element(&Element::Connector(Box::new(conn.clone()))).unwrap();
    assert!((base.font_size - 16.0).abs() < 1e-6);

    // Stretching connected shapes far apart must not enlarge the label.
    conn.points = vec![Point::new(0.0, 0.0), Point::new(1200.0, 0.0)].into_boxed_slice();
    let stretched = layout_for_element(&Element::Connector(Box::new(conn.clone()))).unwrap();
    assert!((stretched.font_size - 16.0).abs() < 1e-6);
    assert_eq!(stretched.lines, base.lines);
    assert!((stretched.mask_width - base.mask_width).abs() < 1e-6);
    assert!((stretched.height - base.height).abs() < 1e-6);

    // Moving connected shapes very close together must not shrink or crush-wrap the label.
    conn.points = vec![Point::new(0.0, 0.0), Point::new(30.0, 0.0)].into_boxed_slice();
    let shrunk = layout_for_element(&Element::Connector(Box::new(conn.clone()))).unwrap();
    assert!((shrunk.font_size - 16.0).abs() < 1e-6);
    assert_eq!(shrunk.lines, base.lines);
    assert!((shrunk.mask_width - base.mask_width).abs() < 1e-6);

    // Explicitly changing the label's own font_size updates the rendered size.
    conn.data.embedded_text.as_mut().unwrap().font_size = 24.0;
    let resized = layout_for_element(&Element::Connector(Box::new(conn))).unwrap();
    assert!((resized.font_size - 24.0).abs() < 1e-6);
}
