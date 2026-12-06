use super::super::utils::PATH_MERGE_DIST;
use super::super::MIN_DRAG_DIST;
use super::drag_ops::grid_step;
use crate::canvas::state::{CanvasInputs, CanvasState, DragOperation};
use crate::model::elements::connector::{ConnectionEnd, SNAP_SCREEN_PX};
use crate::model::elements::path::segment_midpoint;
use crate::model::elements::{Connector, ConnectorVariant, CurveMode, PathPoints};
use crate::model::{Element, Point};
use crate::util::snap_value;
use leptos::{
    SignalGet, SignalGetUntracked, SignalSet, SignalUpdate, SignalWith, SignalWithUntracked,
};

/// Drag a single path point to the current world position, grid-snapped
/// live while Alt is held.
#[inline]
pub(super) fn do_path_point_drag(
    world: Point,
    st: &mut CanvasState,
    props: &mut CanvasInputs,
    idx: usize,
) {
    let target = if st.alt_pressed.get() {
        let step = grid_step(props);
        Point::new(snap_value(world.x, step), snap_value(world.y, step))
    } else {
        world
    };
    let Some(&id) = st.selected_ids.get().first() else {
        return;
    };
    // A line endpoint becomes a connector when it lands on a connection point;
    // an attached connector re-binds when dragged onto another point and
    // detaches as soon as it leaves the snap radius.
    let zoom = props.viewport.get_untracked().zoom.max(0.01);
    let snap = props.scene.with_untracked(|s| {
        s.with_element(id, |el, _| {
            matches!(el, Element::Line(_) | Element::Connector(_))
        })
        .unwrap_or(false)
        .then(|| s.bind_connection(target, SNAP_SCREEN_PX / zoom, Some(id)))
        .flatten()
    });
    props.scene.update(|s| {
        if let Some(mut el) = s.element_by_id_mut(id) {
            place_path_point(&mut el, idx, target, snap);
        }
    });
    st.drag.moving_anchor.set(Some(world));
}

/// Move one path point, converting a line endpoint that lands on a connection
/// point into a connector. Interior line points cannot bind, so they just move.
pub(super) fn place_path_point(
    el: &mut Element,
    idx: usize,
    point: Point,
    snap: Option<(Point, ConnectionEnd)>,
) {
    match el {
        Element::Connector(connector) => {
            let (position, binding) = match snap {
                Some((snapped, binding)) => (snapped, Some(binding)),
                None => (point, None),
            };
            connector.set_endpoint(idx, position, binding);
        }
        Element::Line(line) => {
            let is_endpoint = idx == 0 || idx + 1 == line.points.len();
            let Some((snapped, binding)) = snap.filter(|_| is_endpoint) else {
                if let Some(target) = line.points.get_mut(idx) {
                    *target = point;
                }
                return;
            };
            let variant = match line.line_style.curve_mode {
                CurveMode::Straight => ConnectorVariant::Direct,
                CurveMode::Curved => ConnectorVariant::Curved,
            };
            let mut connector = Connector::from_line(line.clone(), variant, None, None);
            connector.set_endpoint(idx, snapped, Some(binding));
            *el = connector.into();
        }
        _ => {
            if let Some(pts) = el.path_points_mut() {
                if let Some(target) = pts.get_mut(idx) {
                    *target = point;
                }
            }
        }
    }
}

/// Drag a segment midpoint beyond `MIN_DRAG_DIST` to insert a new path point.
#[inline]
pub(super) fn do_path_midpoint_drag(
    world: Point,
    st: &mut CanvasState,
    props: &mut CanvasInputs,
    i: usize,
) {
    if let Some(click) = st.drag.moving_anchor.get() {
        let dist = (world.x - click.x).hypot(world.y - click.y);
        if dist >= MIN_DRAG_DIST {
            let Some(&id) = st.selected_ids.get().first() else {
                return;
            };
            let new_idx = i + 1;
            let (mx, my) = props.scene.with_untracked(|s| {
                s.with_element(id, |el, origin| {
                    let pts = el.path_points()?;
                    let cm = el.curve_mode();
                    let (lx, ly) = segment_midpoint(pts, cm, i)?;
                    Some((lx + origin.x, ly + origin.y))
                })
                .flatten()
                .unwrap_or((world.x, world.y))
            });
            (props.push_snapshot)();
            props.scene.update(|s| {
                if let Some(mut target) = s.element_by_id_mut(id) {
                    if let Some(pts) = target.path_points_mut() {
                        pts.insert(new_idx, Point { x: mx, y: my });
                        if let Some(point) = pts.get_mut(new_idx) {
                            *point = world;
                        }
                    }
                }
            });
            st.drag
                .drag_action
                .set(Some(DragOperation::PathPoint(new_idx)));
            st.drag.moving_anchor.set(Some(world));
            st.drag.last_world.set(Some(world));
        }
    }
}

/// Drag a connector's route handle: the bow point of a curve, or a section
/// midpoint of an elbow.
#[inline]
pub(super) fn do_route_handle_drag(
    world: Point,
    st: &mut CanvasState,
    props: &mut CanvasInputs,
    apply: impl Fn(&mut Connector, Point),
) {
    let Some(&id) = st.selected_ids.get().first() else {
        return;
    };
    props.scene.update(|s| {
        if let Some(mut el) = s.element_by_id_mut(id) {
            if let Element::Connector(connector) = &mut *el {
                apply(connector, world);
            }
        }
    });
    st.drag.moving_anchor.set(Some(world));
    st.drag.last_world.set(Some(world));
}

/// Reshape an elbow from the section the pointer grabbed. Every move rebuilds
/// from the connector captured at pointer-down, so the route follows the
/// pointer without accumulating steps.
#[inline]
pub(super) fn do_elbow_drag(
    world: Point,
    st: &mut CanvasState,
    props: &mut CanvasInputs,
    section: usize,
) {
    let Some(&id) = st.selected_ids.get().first() else {
        return;
    };
    st.drag.drag_originals.with(|originals| {
        let Some(base) = originals.iter().find_map(|el| match el {
            Element::Connector(connector) if connector.data.id == id => Some(connector),
            _ => None,
        }) else {
            return;
        };
        props.scene.update(|s| {
            if let Some(mut el) = s.element_by_id_mut(id) {
                if let Element::Connector(connector) = &mut *el {
                    connector.drag_elbow_section(base, section, world);
                }
            }
        });
    });
    st.drag.moving_anchor.set(Some(world));
    st.drag.last_world.set(Some(world));
}

/// On pointer-up, collapse a path point if it sits too close to its chord.
#[inline]
pub(super) fn finish_path_point_drag(st: &mut CanvasState, props: &mut CanvasInputs, idx: usize) {
    let Some(&id) = st.selected_ids.get().first() else {
        return;
    };
    let merged = props
        .scene
        .with_untracked(|s| {
            s.with_element(id, |el, _| {
                if !el.editable_midpoints() {
                    return false;
                }
                let Some(pts) = el.path_points() else {
                    return false;
                };
                if idx == 0 || idx + 1 >= pts.len() {
                    return false;
                }
                Point::dist_sq_to_segment(pts[idx], pts[idx - 1], pts[idx + 1])
                    < PATH_MERGE_DIST * PATH_MERGE_DIST
            })
        })
        .unwrap_or(false);

    if merged {
        (props.push_snapshot)();
        props.scene.update(|s| {
            if let Some(mut el) = s.element_by_id_mut(id) {
                if let Some(pts) = el.path_points_mut() {
                    if idx < pts.len() {
                        let _ = pts.remove(idx);
                    }
                }
            }
        });
    }
}
