use super::super::utils::{
    frame_focus_badge_rect, handle_positions, selection_bounds, selection_padding, stroke_radius,
    unrotate_for_element, HANDLE_MOVE_RADIUS_PX, HANDLE_RESIZE_RADIUS_PX, HANDLE_ROTATE_RADIUS_PX,
    ROTATE_HANDLE_OFFSET_PX, SELECT_PADDING_PX,
};
use super::{drag_ops, world_per_px};
use crate::canvas::state::{CanvasInputs, CanvasState, DragOperation};
use crate::model::elements::connector::RouteHandle;
use crate::model::elements::path::segment_midpoint;
use crate::model::elements::{Bounds, PathPoints};
use crate::model::interaction::visual_bounds;
use crate::model::resize::ResizeHandle;
use crate::model::{Element, ElementId, Point, Rect};
use leptos::{SignalGetUntracked, SignalSet, SignalUpdate, SignalWithUntracked};

#[inline]
fn within_radius(a: Point, b: Point, radius: f64) -> bool {
    (a.x - b.x).hypot(a.y - b.y) <= radius
}

/// Route handle of a connector under the pointer, if any.
#[inline]
fn route_handle_at(el: &Element, world: Point, radius: f64) -> Option<RouteHandle> {
    let Element::Connector(connector) = el else {
        return None;
    };
    connector
        .route_handles()
        .into_iter()
        .find(|(_, p)| within_radius(world, *p, radius))
        .map(|(kind, _)| kind)
}

/// Which drag a grabbed route handle starts.
#[inline]
fn route_drag_operation(kind: RouteHandle) -> DragOperation {
    match kind {
        RouteHandle::Curve => DragOperation::CurveBend,
        RouteHandle::Elbow(section) => DragOperation::ElbowSection(section),
    }
}

/// Unified hit-test for the 8 resize handles, centre move crosshair, and top
/// rotate handle of a padded selection bounding box.
#[inline]
fn bbox_handle_at(padded: Rect, point: Point, wpx: f64) -> Option<DragOperation> {
    let hpos = handle_positions(
        padded.x,
        padded.y,
        padded.w,
        padded.h,
        ROTATE_HANDLE_OFFSET_PX * wpx,
    );
    let resize_r = HANDLE_RESIZE_RADIUS_PX * wpx;
    for (i, &p) in hpos[..8].iter().enumerate() {
        if within_radius(point, p, resize_r) {
            return Some(DragOperation::Resize(ResizeHandle::from(i)));
        }
    }
    if within_radius(point, hpos[8], HANDLE_MOVE_RADIUS_PX * wpx) {
        return Some(DragOperation::Move);
    }
    if within_radius(point, hpos[9], HANDLE_ROTATE_RADIUS_PX * wpx) {
        return Some(DragOperation::Rotate);
    }
    None
}

/// Check if pointer is on a chart data value handle.
#[inline]
pub(super) fn handle_chart_value_hit(
    world: Point,
    st: &mut CanvasState,
    props: &CanvasInputs,
    el: &Element,
) -> bool {
    let Element::Chart(chart) = el else {
        return false;
    };
    let radius = (HANDLE_RESIZE_RADIUS_PX + 2.0) * world_per_px(props);
    for (idx, p) in chart.value_handles() {
        if within_radius(world, p, radius) {
            (props.push_snapshot)();
            st.drag.drag_originals.set(vec![el.clone()]);
            st.drag
                .drag_action
                .set(Some(DragOperation::ChartValue(idx)));
            st.drag.moving_anchor.set(Some(world));
            st.drag.last_world.set(Some(world));
            return true;
        }
    }
    false
}

/// Check if pointer is on a path-point dot or segment-midpoint ghost handle.
/// On hit, snapshot + set drag action to `PathPoint(i)` / `PathMidpoint(i)`.
#[inline]
pub(super) fn handle_path_point_hit(
    world: Point,
    st: &mut CanvasState,
    props: &CanvasInputs,
    el: &Element,
) -> bool {
    let Some(points) = el.path_points() else {
        return false;
    };
    let radius = HANDLE_RESIZE_RADIUS_PX * world_per_px(props);
    for (i, &p) in points.iter().enumerate() {
        if within_radius(world, p, radius) {
            (props.push_snapshot)();
            st.drag.drag_originals.set(vec![el.clone()]);
            st.drag.drag_action.set(Some(DragOperation::PathPoint(i)));
            st.drag.moving_anchor.set(Some(world));
            st.drag.last_world.set(Some(world));
            return true;
        }
    }
    if let Some(kind) = route_handle_at(el, world, radius) {
        (props.push_snapshot)();
        st.drag.drag_originals.set(vec![el.clone()]);
        st.drag.drag_action.set(Some(route_drag_operation(kind)));
        st.drag.moving_anchor.set(Some(world));
        st.drag.last_world.set(Some(world));
        return true;
    }
    // Connectors route themselves; inserting a bend would fight the variant.
    if !el.editable_midpoints() {
        return false;
    }
    let cm = el.curve_mode();
    for i in 0..points.len().saturating_sub(1) {
        let Some((mx, my)) = segment_midpoint(points, cm, i) else {
            continue;
        };
        if within_radius(world, Point::new(mx, my), radius) {
            st.drag.drag_originals.set(vec![el.clone()]);
            st.drag
                .drag_action
                .set(Some(DragOperation::PathMidpoint(i)));
            st.drag.moving_anchor.set(Some(world));
            st.drag.last_world.set(Some(world));
            return true;
        }
    }
    false
}

/// Check if pointer is on the move cross icon above a path-element.
#[inline]
pub(super) fn handle_path_move_icon(
    world: Point,
    st: &mut CanvasState,
    props: &CanvasInputs,
    el: &Element,
) -> bool {
    if el.path_points().is_none() {
        return false;
    }
    let b = el.bounds();
    let wpx = world_per_px(props);
    let icon = Point::new(b.x + b.w / 2.0, b.y - ROTATE_HANDLE_OFFSET_PX * wpx);
    if within_radius(world, icon, HANDLE_MOVE_RADIUS_PX * wpx) {
        drag_ops::begin_move_drag(world, st, props, vec![el.clone()], &[el.id()]);
        return true;
    }
    false
}

pub(super) fn handle_selection_handles(
    world: Point,
    st: &mut CanvasState,
    props: &CanvasInputs,
    ids: &[ElementId],
    els: &[Element],
) -> bool {
    if ids.len() == 1
        && els
            .iter()
            .find(|e| e.id() == ids[0])
            .is_some_and(|el| el.path_points().is_some())
    {
        return false;
    }

    let test = if ids.len() == 1 {
        els.iter()
            .find(|e| e.id() == ids[0])
            .map(|el| unrotate_for_element(world, el))
            .unwrap_or(world)
    } else {
        world
    };

    let Some(bounds) = selection_bounds(ids, els) else {
        return false;
    };

    let wpx = world_per_px(props);
    let padded = bounds.padded(selection_padding(ids, els, wpx));

    // On-canvas "Focus" pill above the top-right corner of a single selected Frame.
    if ids.len() == 1 {
        if let Some(Element::Frame(frame)) = els.iter().find(|e| e.id() == ids[0]) {
            let badge = frame_focus_badge_rect(padded, wpx);
            if badge.contains_point(test) {
                let rect = frame.bounds();
                let screen = crate::util::window_size();
                props
                    .viewport
                    .update(|vp| vp.fit_rect(rect, screen, 72.0, 0.1, 20.0));
                return true;
            }
        }
    }

    let Some(op) = bbox_handle_at(padded, test, wpx) else {
        return false;
    };
    let mut originals: Vec<Element> = els
        .iter()
        .filter(|el| ids.contains(&el.id()))
        .cloned()
        .collect();

    match op {
        DragOperation::Resize(_) => {
            if ids.len() > 1 {
                originals.extend(
                    props
                        .scene
                        .with_untracked(|s| s.doubly_bound_connectors(ids)),
                );
            }
            (props.push_snapshot)();
            st.drag.drag_action.set(Some(op));
            st.drag.moving_anchor.set(Some(world));
            st.drag.drag_bounds.set(Some(bounds));
            st.drag.last_world.set(Some(world));
            st.drag.drag_originals.set(originals);
            true
        }
        DragOperation::Move => {
            drag_ops::begin_move_drag(world, st, props, originals, ids);
            st.drag.moving_anchor.get_untracked().is_some()
        }
        DragOperation::Rotate => {
            originals.extend(
                props
                    .scene
                    .with_untracked(|s| s.doubly_bound_connectors(ids)),
            );
            (props.push_snapshot)();
            let center = padded.center();
            st.drag.drag_action.set(Some(DragOperation::Rotate));
            st.drag.drag_angle.set(Some(
                (world.y - center.y).atan2(world.x - center.x) + std::f64::consts::FRAC_PI_2,
            ));
            st.drag.moving_anchor.set(Some(world));
            st.drag.drag_bounds.set(Some(bounds));
            st.drag.overlay_freeze.set(Some(bounds));
            st.drag.drag_originals.set(originals);
            true
        }
        _ => false,
    }
}

/// Figure out which handle (if any) the cursor is hovering over.
/// Used to set the `hovered_handle` signal for cursor style feedback.
#[inline]
pub(super) fn detect_hovered_handle(
    world: Point,
    st: &CanvasState,
    props: &CanvasInputs,
) -> Option<DragOperation> {
    let ids = st.selected_ids.get_untracked();
    if ids.is_empty() {
        return None;
    }
    // `with_untracked` instead of `get`: hover runs on every pointer move and must
    // not deep-clone the whole scene or track reactive dependencies.
    let wpx = world_per_px(props);
    let resize_radius = HANDLE_RESIZE_RADIUS_PX * wpx;
    let move_radius = HANDLE_MOVE_RADIUS_PX * wpx;
    props.scene.with_untracked(|s| {
        // A single selection is the common case, and hover runs on every
        // pointer move: read the element in place rather than deep-cloning a
        // large path (freehand/line) just to hit-test its handles. Chunk-stored
        // geometry is read in its own frame, so the pointer is shifted into it.
        if let [id] = ids[..] {
            return s
                .with_element(id, |el, origin| {
                    let local = Point::new(world.x - origin.x, world.y - origin.y);
                    if let Element::Chart(chart) = el {
                        let chart_r = (HANDLE_RESIZE_RADIUS_PX + 2.0) * wpx;
                        for (idx, p) in chart.value_handles() {
                            if within_radius(local, p, chart_r) {
                                return Some(DragOperation::ChartValue(idx));
                            }
                        }
                    }
                    if let Some(points) = el.path_points() {
                        for (i, &p) in points.iter().enumerate() {
                            if within_radius(local, p, resize_radius) {
                                return Some(DragOperation::PathPoint(i));
                            }
                        }
                        if let Some(kind) = route_handle_at(el, local, resize_radius) {
                            return Some(route_drag_operation(kind));
                        }
                        if el.editable_midpoints() {
                            let cm = el.curve_mode();
                            for i in 0..points.len().saturating_sub(1) {
                                if let Some((mx, my)) = segment_midpoint(points, cm, i) {
                                    if within_radius(local, Point::new(mx, my), resize_radius) {
                                        return Some(DragOperation::PathMidpoint(i));
                                    }
                                }
                            }
                        }
                        let b = el.bounds();
                        let icon = Point::new(b.x + b.w / 2.0, b.y - ROTATE_HANDLE_OFFSET_PX * wpx);
                        if within_radius(local, icon, move_radius) {
                            return Some(DragOperation::Move);
                        }
                        return None;
                    }
                    let test = unrotate_for_element(local, el);
                    let padded =
                        visual_bounds(el).padded(SELECT_PADDING_PX * wpx + stroke_radius(el));
                    bbox_handle_at(padded, test, wpx)
                })
                .flatten();
        }

        let els = s.elements_for_ids(&ids);
        selection_bounds(&ids, &els).and_then(|b| {
            let padded = b.padded(selection_padding(&ids, &els, wpx));
            bbox_handle_at(padded, world, wpx)
        })
    })
}
