use super::path_drag::place_path_point;
use super::*;
use crate::model::elements::{ConnectionEnd, ConnectorVariant, CurveMode, FromDrag, Line};
use crate::model::{Element, Scene};
use leptos::{create_rw_signal, Signal};

fn line(points: &[Point]) -> Element {
    let mut line = Line::from_drag(
        Point::new(0.0, 0.0),
        Point::new(100.0, 0.0),
        crate::model::Color::new(crate::model::Color::WHITE),
        false,
    );
    line.points = points.to_vec().into_boxed_slice();
    Element::Line(line)
}

fn binding(binding: ConnectionEnd) -> Option<(Point, ConnectionEnd)> {
    Some((Point::new(100.0, 50.0), binding))
}

#[test]
fn line_endpoint_on_a_connection_point_becomes_a_connector() {
    let mut el = line(&[Point::new(0.0, 0.0), Point::new(100.0, 0.0)]);
    let end = ConnectionEnd::new(7, 4);
    place_path_point(&mut el, 1, Point::new(100.0, 0.0), binding(end));
    let Element::Connector(connector) = el else {
        panic!("expected connector");
    };
    assert_eq!(connector.end_binding, Some(end));
    assert_eq!(connector.start_binding, None);
    assert_eq!(connector.points[1], Point::new(100.0, 50.0));
    assert_eq!(connector.variant, ConnectorVariant::Direct);
}

#[test]
fn curved_line_keeps_its_curve_when_converted() {
    let points = [
        Point::new(0.0, 0.0),
        Point::new(50.0, 20.0),
        Point::new(100.0, 0.0),
    ];
    let mut el = line(&points);
    let Element::Line(line) = &mut el else {
        panic!("expected line");
    };
    line.line_style.curve_mode = CurveMode::Curved;
    let end = ConnectionEnd::new(2, 8);
    place_path_point(&mut el, 2, points[2], binding(end));
    let Element::Connector(connector) = el else {
        panic!("expected connector");
    };
    assert_eq!(connector.variant, ConnectorVariant::Curved);
    assert_eq!(connector.end_binding, Some(end));
    assert_eq!(connector.points.len(), 3);
}

#[test]
fn line_interior_point_cannot_bind() {
    let mut el = line(&[
        Point::new(0.0, 0.0),
        Point::new(50.0, 0.0),
        Point::new(100.0, 0.0),
    ]);
    let end = ConnectionEnd::new(2, 4);
    place_path_point(&mut el, 1, Point::new(60.0, 0.0), binding(end));
    let Element::Line(line) = el else {
        panic!("expected line");
    };
    assert_eq!(line.points[1], Point::new(60.0, 0.0));
}

#[test]
fn unsnapped_line_endpoint_stays_a_line() {
    let mut el = line(&[Point::new(0.0, 0.0), Point::new(100.0, 0.0)]);
    place_path_point(&mut el, 0, Point::new(10.0, 10.0), None);
    let Element::Line(line) = el else {
        panic!("expected line");
    };
    assert_eq!(line.points[0], Point::new(10.0, 10.0));
}

#[test]
fn double_click_text_enters_text_edit_mode() {
    let runtime = leptos::create_runtime();
    let selected_ids = create_rw_signal(Vec::new());
    let chart_editing_id = create_rw_signal(None);
    let mut st = CanvasState::new(selected_ids, chart_editing_id);
    let scene_sig = create_rw_signal(Scene::new());
    let mut text = crate::model::Text {
        data: crate::model::ElementData::new(1),
        wrapped: crate::model::elements::text::WrappedText::new("Sample text"),
        align: crate::model::TextAlign::Left,
    };
    text.data.world_point = Point::new(100.0, 100.0);
    text.recalc();
    scene_sig.update(|s| s.add_element(Element::Text(text)));

    let props = CanvasInputs {
        selected_ids,
        cursor_screen: create_rw_signal((0.0, 0.0)),
        cursor_world: create_rw_signal(Point::new(0.0, 0.0)),
        viewport: create_rw_signal(crate::canvas::Viewport::default()),
        selected_tool: create_rw_signal(crate::ui::dock::Tool::Rectangle),
        canvas_mode: create_rw_signal(crate::canvas::CanvasMode::Select),
        scene: scene_sig,
        settings: create_rw_signal(crate::canvas::settings::CanvasSettings::default()),
        hide_center: create_rw_signal(false),
        push_snapshot: std::rc::Rc::new(|| ()),
        discard_snapshot: std::rc::Rc::new(|| ()),
        export_crop_active: create_rw_signal(false),
        on_crop_export: create_rw_signal(None),
        default_style: create_rw_signal(crate::model::ElementStyle::default()),
        default_line_style: create_rw_signal(crate::model::LineStyle::default()),
        default_connector_variant: create_rw_signal(ConnectorVariant::Direct),
        default_chart_style: create_rw_signal(crate::model::ChartStyle::default()),
        default_frame_style: create_rw_signal(crate::model::FrameStyle::default()),
        chart_editing_id,
        theme_open: create_rw_signal(false),
        modal_open: Signal::derive(|| false),
        on_context_menu: std::rc::Rc::new(|_, _| ()),
        pending_placement: create_rw_signal(None),
    };

    // First click (detail = 1) does not enter edit mode:
    assert!(!handle_text_double_click(
        1,
        Point::new(110.0, 105.0),
        &mut st,
        &props
    ));
    assert_eq!(st.text_edit.editing_id.get(), None);

    // Double click (detail = 2) enters edit mode:
    assert!(handle_text_double_click(
        2,
        Point::new(110.0, 105.0),
        &mut st,
        &props
    ));
    assert_eq!(st.text_edit.editing_id.get(), Some(1));
    assert!(!st.text_edit.editing_embedded.get());
    assert!(!st.text_edit.editing_new.get());
    assert_eq!(st.text_edit.edit_text.get(), "Sample text");

    runtime.dispose();
}

fn make_test_inputs(
    scene_sig: leptos::RwSignal<Scene>,
    selected_ids: leptos::RwSignal<Vec<ElementId>>,
) -> (CanvasState, CanvasInputs) {
    let chart_editing_id = create_rw_signal(None);
    let st = CanvasState::new(selected_ids, chart_editing_id);
    let props = CanvasInputs {
        selected_ids,
        cursor_screen: create_rw_signal((0.0, 0.0)),
        cursor_world: create_rw_signal(Point::new(0.0, 0.0)),
        viewport: create_rw_signal(crate::canvas::Viewport::default()),
        selected_tool: create_rw_signal(crate::ui::dock::Tool::Rectangle),
        canvas_mode: create_rw_signal(crate::canvas::CanvasMode::Select),
        scene: scene_sig,
        settings: create_rw_signal(crate::canvas::settings::CanvasSettings::default()),
        hide_center: create_rw_signal(false),
        push_snapshot: std::rc::Rc::new(|| ()),
        discard_snapshot: std::rc::Rc::new(|| ()),
        export_crop_active: create_rw_signal(false),
        on_crop_export: create_rw_signal(None),
        default_style: create_rw_signal(crate::model::ElementStyle::default()),
        default_line_style: create_rw_signal(crate::model::LineStyle::default()),
        default_connector_variant: create_rw_signal(ConnectorVariant::Direct),
        default_chart_style: create_rw_signal(crate::model::ChartStyle::default()),
        default_frame_style: create_rw_signal(crate::model::FrameStyle::default()),
        chart_editing_id,
        theme_open: create_rw_signal(false),
        modal_open: Signal::derive(|| false),
        on_context_menu: std::rc::Rc::new(|_, _| ()),
        pending_placement: create_rw_signal(None),
    };
    (st, props)
}

fn scene_with_connected_shapes(connector: Connector) -> Scene {
    use crate::model::{ElementData, Rectangle};
    let mut s = Scene::new();
    for (x, y) in [(0.0, 0.0), (200.0, 100.0)] {
        let mut rd = ElementData::new(0);
        rd.world_point = Point::new(x, y);
        rd.width = 100.0;
        rd.height = 100.0;
        s.add_element(Element::Rectangle(Rectangle { data: rd }));
    }
    s.add_element(Element::Connector(connector));
    s.sync_all_connectors();
    s
}

#[test]
fn multi_select_rotate_spins_elbow_connector_with_selection() {
    let runtime = leptos::create_runtime();
    let mut conn = Connector::new(
        Point::new(100.0, 50.0),
        Point::new(200.0, 150.0),
        crate::model::Color::new(crate::model::Color::WHITE),
        ConnectorVariant::Straight,
    );
    conn.start_binding = Some(ConnectionEnd::new(1, 5));
    conn.end_binding = Some(ConnectionEnd::new(2, 3));
    let base = conn.clone();
    conn.drag_elbow_section(&base, 0, Point::new(125.0, 90.0));

    for selection in [vec![1, 2, 3], vec![1, 2]] {
        let scene_sig = create_rw_signal(scene_with_connected_shapes(conn.clone()));
        let selected_ids = create_rw_signal(selection.clone());
        let (mut st, mut props) = make_test_inputs(scene_sig, selected_ids);

        let before_route = match scene_sig.get_untracked().element_by_id(3).unwrap() {
            Element::Connector(c) => c.route_points(),
            _ => unreachable!(),
        };
        let els = scene_sig.get_untracked().elements_for_ids(&selection);
        let bounds = super::super::utils::selection_bounds(&selection, &els).unwrap();
        let wpx = props.viewport.get_untracked().world_per_px();
        let padded = bounds.padded(super::super::utils::selection_padding(
            &selection, &els, wpx,
        ));
        let rotate_handle = Point::new(
            padded.x + padded.w / 2.0,
            padded.y - super::super::utils::ROTATE_HANDLE_OFFSET_PX * wpx,
        );

        assert!(hit_test::handle_selection_handles(
            rotate_handle,
            &mut st,
            &props,
            &selection,
            &els,
        ));

        // Drag the rotate handle 90 degrees clockwise around the selection centre.
        let pivot = bounds.center();
        let mut target = rotate_handle;
        target.rotate_around(pivot, std::f64::consts::FRAC_PI_2);
        drag_ops::do_rotate(target, &mut st, &mut props);

        let after_route = match scene_sig.get_untracked().element_by_id(3).unwrap() {
            Element::Connector(c) => c.route_points(),
            _ => unreachable!(),
        };
        assert_eq!(after_route.len(), before_route.len());
        for (orig, rotated) in before_route.iter().zip(after_route.iter()) {
            let mut expected = *orig;
            expected.rotate_around(pivot, std::f64::consts::FRAC_PI_2);
            assert!(
                (rotated.x - expected.x).abs() < 1e-6 && (rotated.y - expected.y).abs() < 1e-6,
                "selection {selection:?}: expected {expected:?}, got {rotated:?}"
            );
        }
    }

    runtime.dispose();
}

#[test]
fn multi_select_rotate_and_cancel_carry_multipoint_connector_when_only_shapes_selected() {
    let runtime = leptos::create_runtime();
    let mut conn = Connector::new(
        Point::new(100.0, 50.0),
        Point::new(200.0, 150.0),
        crate::model::Color::new(crate::model::Color::WHITE),
        ConnectorVariant::Direct,
    );
    conn.points = vec![
        Point::new(100.0, 50.0),
        Point::new(140.0, 20.0),
        Point::new(170.0, 180.0),
        Point::new(200.0, 150.0),
    ]
    .into_boxed_slice();
    conn.start_binding = Some(ConnectionEnd::new(1, 5));
    conn.end_binding = Some(ConnectionEnd::new(2, 3));

    let selection = vec![1, 2];
    let scene_sig = create_rw_signal(scene_with_connected_shapes(conn));
    let selected_ids = create_rw_signal(selection.clone());
    let (mut st, mut props) = make_test_inputs(scene_sig, selected_ids);

    let before_pts = match scene_sig.get_untracked().element_by_id(3).unwrap() {
        Element::Connector(c) => c.points.to_vec(),
        _ => unreachable!(),
    };
    let els = scene_sig.get_untracked().elements_for_ids(&selection);
    let bounds = super::super::utils::selection_bounds(&selection, &els).unwrap();
    let wpx = props.viewport.get_untracked().world_per_px();
    let padded = bounds.padded(super::super::utils::selection_padding(
        &selection, &els, wpx,
    ));
    let rotate_handle = Point::new(
        padded.x + padded.w / 2.0,
        padded.y - super::super::utils::ROTATE_HANDLE_OFFSET_PX * wpx,
    );

    assert!(hit_test::handle_selection_handles(
        rotate_handle,
        &mut st,
        &props,
        &selection,
        &els,
    ));

    let pivot = bounds.center();
    let mut target = rotate_handle;
    target.rotate_around(pivot, std::f64::consts::FRAC_PI_3);
    drag_ops::do_rotate(target, &mut st, &mut props);

    let after_pts = match scene_sig.get_untracked().element_by_id(3).unwrap() {
        Element::Connector(c) => c.points.to_vec(),
        _ => unreachable!(),
    };
    assert_eq!(after_pts.len(), before_pts.len());
    for (orig, rotated) in before_pts.iter().zip(after_pts.iter()) {
        let mut expected = *orig;
        expected.rotate_around(pivot, std::f64::consts::FRAC_PI_3);
        assert!((rotated.x - expected.x).abs() < 1e-6);
        assert!((rotated.y - expected.y).abs() < 1e-6);
    }

    // Cancelling the drag restores both shapes and the doubly-bound connector.
    drag_ops::cancel_drag(&mut st, &mut props);
    let restored_pts = match scene_sig.get_untracked().element_by_id(3).unwrap() {
        Element::Connector(c) => c.points.to_vec(),
        _ => unreachable!(),
    };
    assert_eq!(restored_pts, before_pts);

    runtime.dispose();
}

#[test]
fn detect_hovered_handle_unrotates_rotated_element() {
    use crate::model::resize::ResizeHandle;
    use crate::model::{ElementData, Rectangle};

    let runtime = leptos::create_runtime();
    let mut scene = Scene::new();
    let mut rd = ElementData::new(0);
    rd.world_point = Point::new(100.0, 100.0);
    rd.width = 100.0;
    rd.height = 100.0;
    rd.rotation = std::f64::consts::FRAC_PI_2;
    scene.add_element(Element::Rectangle(Rectangle { data: rd }));

    let scene_sig = create_rw_signal(scene);
    let selected_ids = create_rw_signal(vec![1]);
    let (st, props) = make_test_inputs(scene_sig, selected_ids);

    let els = scene_sig.get_untracked().elements_for_ids(&[1]);
    let wpx = props.viewport.get_untracked().world_per_px();
    let bounds = super::super::utils::selection_bounds(&[1], &els).unwrap();
    let padded = bounds.padded(super::super::utils::selection_padding(&[1], &els, wpx));
    let pivot = bounds.center();
    let hpos = super::super::utils::handle_positions(
        padded.x,
        padded.y,
        padded.w,
        padded.h,
        super::super::utils::ROTATE_HANDLE_OFFSET_PX * wpx,
    );

    // Unrotated rotate handle (above top) should NOT match when rotated 90 degrees.
    assert_eq!(hit_test::detect_hovered_handle(hpos[9], &st, &props), None);

    // Rotated rotate handle (to the right) MUST match DragOperation::Rotate.
    let mut rotated_rotate = hpos[9];
    rotated_rotate.rotate_around(pivot, std::f64::consts::FRAC_PI_2);
    assert_eq!(
        hit_test::detect_hovered_handle(rotated_rotate, &st, &props),
        Some(DragOperation::Rotate)
    );

    // Rotated NW corner (now at top-right) MUST match Resize(Nw).
    let mut rotated_nw = hpos[0];
    rotated_nw.rotate_around(pivot, std::f64::consts::FRAC_PI_2);
    assert_eq!(
        hit_test::detect_hovered_handle(rotated_nw, &st, &props),
        Some(DragOperation::Resize(ResizeHandle::Nw))
    );

    runtime.dispose();
}

#[test]
fn single_path_element_does_not_expose_phantom_bbox_handles() {
    let runtime = leptos::create_runtime();
    let mut scene = Scene::new();
    // Diagonal line from (0, 0) to (100, 100): its bbox corners (100, 0) and (0, 100)
    // are far from the endpoints and midpoint (50, 50).
    scene.add_element(line(&[Point::new(0.0, 0.0), Point::new(100.0, 100.0)]));

    let scene_sig = create_rw_signal(scene);
    let selected_ids = create_rw_signal(vec![1]);
    let (mut st, mut props) = make_test_inputs(scene_sig, selected_ids);

    // Midpoint ghost handle hovers as PathMidpoint(0).
    assert_eq!(
        hit_test::detect_hovered_handle(Point::new(50.0, 50.0), &st, &props),
        Some(DragOperation::PathMidpoint(0))
    );

    // Padded NE bbox corner of the line's bounds must NOT trigger a phantom Resize handle.
    let els = scene_sig.get_untracked().elements_for_ids(&[1]);
    let wpx = props.viewport.get_untracked().world_per_px();
    let padded = super::super::utils::selection_bounds(&[1], &els)
        .unwrap()
        .padded(super::super::utils::selection_padding(&[1], &els, wpx));
    let phantom_ne = Point::new(padded.x + padded.w, padded.y);
    assert_eq!(
        hit_test::detect_hovered_handle(phantom_ne, &st, &props),
        None
    );
    assert!(!hit_test::handle_selection_handles(
        phantom_ne,
        &mut st,
        &props,
        &[1],
        &els
    ));

    // Clicking the phantom NE corner via select_pointer_down must not start a Resize drag.
    select_pointer_down(1, phantom_ne, &mut st, &mut props);
    assert_eq!(st.drag.drag_action.get_untracked(), None);

    runtime.dispose();
}

#[test]
fn path_drags_do_not_panic_when_selection_is_cleared_mid_drag() {
    let runtime = leptos::create_runtime();
    let mut scene = Scene::new();
    scene.add_element(line(&[Point::new(0.0, 0.0), Point::new(100.0, 0.0)]));
    let scene_sig = create_rw_signal(scene);
    let selected_ids = create_rw_signal(Vec::new());
    let (mut st, mut props) = make_test_inputs(scene_sig, selected_ids);

    st.drag.moving_anchor.set(Some(Point::new(0.0, 0.0)));
    path_drag::do_path_point_drag(Point::new(20.0, 20.0), &mut st, &mut props, 0);
    path_drag::do_path_midpoint_drag(Point::new(50.0, 20.0), &mut st, &mut props, 0);
    path_drag::finish_path_point_drag(&mut st, &mut props, 0);

    runtime.dispose();
}

#[test]
fn edge_follow_updates_smart_guide_frame_and_targets() {
    use crate::model::{ElementData, Rectangle};

    let runtime = leptos::create_runtime();
    let mut scene = Scene::new();
    let mut r1 = ElementData::new(0);
    r1.world_point = Point::new(0.0, 0.0);
    r1.width = 50.0;
    r1.height = 50.0;
    scene.add_element(Element::Rectangle(Rectangle { data: r1 }));

    let mut r2 = ElementData::new(0);
    r2.world_point = Point::new(1500.0, 0.0);
    r2.width = 50.0;
    r2.height = 50.0;
    scene.add_element(Element::Rectangle(Rectangle { data: r2 }));

    let scene_sig = create_rw_signal(scene);
    let selected_ids = create_rw_signal(vec![1]);
    let (mut st, mut props) = make_test_inputs(scene_sig, selected_ids);
    st.screen_size.set(Point::new(800.0, 600.0));

    let els = scene_sig.get_untracked().elements_for_ids(&[1]);
    drag_ops::begin_move_drag(Point::new(25.0, 25.0), &mut st, &props, els, &[1]);

    // Initially r2 at x=1500 is off-screen so not in smart_guide_targets.
    assert!(st
        .drag
        .smart_guide_targets
        .with_untracked(|t| t.iter().all(|g| g.id != 2)));
    let before_frame = st.drag.smart_guide_frame.get_untracked().unwrap();

    // Edge-scroll right by 1400 world units so r2 enters the viewport.
    drag_ops::translate_moving_shape_and_camera(&mut st, &mut props, 1400.0, 20.0);

    let after_frame = st.drag.smart_guide_frame.get_untracked().unwrap();
    assert_eq!(after_frame, before_frame.translated(1400.0, 20.0));
    assert!(st
        .drag
        .smart_guide_targets
        .with_untracked(|t| t.iter().any(|g| g.id == 2)));

    runtime.dispose();
}
