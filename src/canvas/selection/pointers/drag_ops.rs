use crate::canvas::smart_guides::{self, GuideBox, SmartGuideState};
use crate::canvas::state::{CanvasInputs, CanvasState, DragOperation};
use crate::model::elements::{connector, Resize, Rotate};
use crate::model::interaction::{
    guide_bounds, guide_frame, guide_union_bounds, guide_union_frame, GuideFrame,
};
use crate::model::resize::ResizeContext;
use crate::model::{Element, ElementId, Point, Rect, Scene};
use crate::util::snap_value;
use leptos::{
    SignalGet, SignalGetUntracked, SignalSet, SignalUpdate, SignalWith, SignalWithUntracked,
};

/// Grid step (world units) for Alt snapping. Reads the grid-size setting, so
/// snapping follows the configured grid and keeps working when the grid is
/// hidden.
#[inline]
pub(super) fn grid_step(props: &CanvasInputs) -> f64 {
    props.settings.get_untracked().grid_size.px().max(1.0)
}

/// Capture the elements in view that smart guides may snap against when a move starts.
#[inline]
fn capture_smart_guide_targets(st: &mut CanvasState, props: &CanvasInputs, ids: &[ElementId]) {
    let view = props
        .viewport
        .get_untracked()
        .visible_rect(st.screen_size.get_untracked())
        .padded(2.0);
    let targets = props.scene.with_untracked(|scene| {
        let mut out = Vec::new();
        scene.for_each_visible_element(view, |el, origin| {
            if ids.contains(&el.id()) {
                return;
            }
            let bounds = guide_bounds(el);
            let frame = guide_frame(el);
            out.push(GuideBox {
                id: el.id(),
                bounds: Rect::new(bounds.x + origin.x, bounds.y + origin.y, bounds.w, bounds.h),
                frame: frame.translated(origin.x, origin.y),
            });
        });
        out
    });
    st.drag.smart_guide_targets.set(targets);
}

fn start_move_drag_inner(
    world: Point,
    st: &mut CanvasState,
    props: &CanvasInputs,
    els: Vec<Element>,
    ids: &[ElementId],
    push_snapshot: bool,
) {
    let Some(bounds) = guide_union_bounds(ids, &els) else {
        return;
    };
    let smart_frame = guide_union_frame(ids, &els);
    let mut originals = els;
    let mut excluded_ids: Vec<ElementId> = ids.to_vec();
    for conn in props
        .scene
        .with_untracked(|s| s.doubly_bound_connectors(ids))
    {
        excluded_ids.push(conn.id());
        originals.push(conn);
    }
    if push_snapshot {
        (props.push_snapshot)();
    }
    st.drag.drag_action.set(Some(DragOperation::Move));
    st.drag.moving_anchor.set(Some(world));
    st.drag.drag_bounds.set(Some(bounds));
    st.drag.smart_guide_frame.set(smart_frame);
    st.drag.last_world.set(Some(world));
    st.drag.move_applied.set(Point::default());
    st.drag.drag_originals.set(originals);
    capture_smart_guide_targets(st, props, &excluded_ids);
}

/// Capture the drag originals, bounds, and operation for an element move.
pub(super) fn begin_move_drag(
    world: Point,
    st: &mut CanvasState,
    props: &CanvasInputs,
    els: Vec<Element>,
    ids: &[ElementId],
) {
    start_move_drag_inner(world, st, props, els, ids, true);
}

/// Start an interactive move for a newly inserted collection snippet.
pub(crate) fn begin_placement_move(
    world: Point,
    st: &mut CanvasState,
    props: &CanvasInputs,
    ids: &[ElementId],
) {
    let els = props.scene.with_untracked(|s| s.elements_for_ids(ids));
    start_move_drag_inner(world, st, props, els, ids, false);
}

/// Re-pin connectors bound to any moved shape. Drag frames restore every
/// selected element from its original before re-applying the transform, so a
/// selected connector is written after (or before) the shape it follows and
/// can be left holding a stale endpoint. Run this once after the whole
/// selection has been written.
pub(super) fn refresh_bound_connectors(s: &mut Scene, originals: &[Element]) {
    for original in originals {
        if connector::connection_points(original).is_some() {
            s.refresh_connectors_for(original.id());
        }
    }
}

/// Apply a resize drag to all selected elements, restoring from originals each frame.
#[inline]
pub(super) fn do_resize(world: Point, st: &mut CanvasState, props: &mut CanvasInputs) {
    if let Some(b) = st.drag.drag_bounds.get() {
        let Some(start_world) = st.drag.moving_anchor.get() else {
            return;
        };
        st.drag.last_world.set(Some(world));
        let multi = st.selected_ids.with_untracked(|ids| ids.len() > 1);
        let alt = st.alt_pressed.get();
        let shift = st.shift_pressed.get();
        let handle = match st.drag.drag_action.get() {
            Some(DragOperation::Resize(h)) => h,
            _ => return,
        };
        props.scene.update(|s| {
            st.drag.drag_originals.with(|originals| {
                for orig in originals {
                    if let Some(mut el) = s.element_by_id_mut(orig.id()) {
                        let ctx = ResizeContext {
                            orig,
                            handle,
                            pointer_world: world,
                            start_world,
                            shift,
                            alt,
                            multi,
                            bx: b.x,
                            by: b.y,
                            bw: b.w,
                            bh: b.h,
                        };
                        el.resize(&ctx);
                    }
                }
                refresh_bound_connectors(s, originals);
            });
        });
    }
}

/// Apply a rotation drag: compute normalised delta from initial angle,
/// snap if Shift held, restore originals and re-apply total delta.
#[inline]
pub(super) fn do_rotate(world: Point, st: &mut CanvasState, props: &mut CanvasInputs) {
    if let Some(b) = st.drag.drag_bounds.get() {
        let cx = b.x + b.w / 2.0;
        let cy = b.y + b.h / 2.0;
        if let Some(initial_angle) = st.drag.drag_angle.get() {
            let current_angle = (world.y - cy).atan2(world.x - cx) + std::f64::consts::FRAC_PI_2;
            let mut delta = current_angle - initial_angle;
            if delta > std::f64::consts::PI {
                delta -= std::f64::consts::TAU;
            } else if delta < -std::f64::consts::PI {
                delta += std::f64::consts::TAU;
            }
            if st.shift_pressed.get() {
                let step = std::f64::consts::TAU / 24.0;
                delta = (delta / step).round() * step;
            }
            props.scene.update(|s| {
                st.drag.drag_originals.with(|originals| {
                    for orig in originals {
                        if let Some(mut el) = s.element_by_id_mut(orig.id()) {
                            *el = orig.clone();
                            el.rotate_around(Point { x: cx, y: cy }, delta);
                        }
                    }
                    refresh_bound_connectors(s, originals);
                });
            });
            st.drag.rotation_delta.set(delta);
        }
    }
}

/// Drag a chart's data value handle (bar top, line node, or donut slice).
#[inline]
pub(super) fn do_chart_value_drag(
    world: Point,
    anchor: Point,
    st: &mut CanvasState,
    props: &mut CanvasInputs,
    idx: usize,
) {
    let Some(&id) = st.selected_ids.get().first() else {
        return;
    };
    let Some((base_max, base_item_value)) = st.drag.drag_originals.with(|originals| {
        originals.iter().find_map(|el| match el {
            Element::Chart(chart) if chart.data.id == id => {
                let val = chart.items.get(idx).map(|item| item.value).unwrap_or(0.0);
                Some((chart.scale_max(), val))
            }
            _ => None,
        })
    }) else {
        return;
    };
    props.scene.update(|s| {
        if let Some(mut el) = s.element_by_id_mut(id) {
            if let Element::Chart(chart) = &mut *el {
                chart.set_value_from_world(idx, world, base_max, base_item_value, anchor);
            }
        }
    });
    st.drag.last_world.set(Some(world));
}

/// Offset all selected elements by the delta since the drag anchor.
#[inline]
pub(super) fn do_move(world: Point, anchor: Point, st: &mut CanvasState, props: &mut CanvasInputs) {
    let Some(bounds) = st.drag.drag_bounds.get_untracked() else {
        return;
    };
    let raw_dx = world.x - anchor.x;
    let raw_dy = world.y - anchor.y;
    let smart_enabled = st.shift_pressed.get_untracked()
        && matches!(
            st.drag.drag_action.get_untracked(),
            Some(DragOperation::Move)
        );
    let (snap_dx, snap_dy, next_guides) = if smart_enabled {
        let viewport = props.viewport.get_untracked();
        let visible = viewport.visible_rect(st.screen_size.get_untracked());
        st.drag.smart_guides.with(|previous| {
            st.drag.smart_guide_frame.with(|frame| {
                st.drag.smart_guide_targets.with(|targets| {
                    let proposed =
                        Rect::new(bounds.x + raw_dx, bounds.y + raw_dy, bounds.w, bounds.h);
                    let frame = frame
                        .unwrap_or_else(|| GuideFrame::rect(bounds))
                        .translated(raw_dx, raw_dy);
                    let resolution = smart_guides::resolve_move(
                        proposed,
                        frame,
                        targets,
                        visible,
                        viewport.zoom,
                        previous,
                    );
                    (resolution.snap_dx, resolution.snap_dy, resolution.state)
                })
            })
        })
    } else if st.alt_pressed.get_untracked()
        && st.drag.quick_clone_ids.with_untracked(Option::is_none)
    {
        // Alt grid-snaps live, like Shift snaps to the smart guides: the
        // selection's top-left tracks the nearest grid intersection while the
        // drag runs, and the raw delta resumes when Alt is released.
        let step = grid_step(props);
        let x = bounds.x + raw_dx;
        let y = bounds.y + raw_dy;
        (
            snap_value(x, step) - x,
            snap_value(y, step) - y,
            SmartGuideState::default(),
        )
    } else {
        (0.0, 0.0, SmartGuideState::default())
    };
    let dx = raw_dx + snap_dx;
    let dy = raw_dy + snap_dy;
    // Apply only the step since the last frame. Restoring every selected
    // element from its captured original would deep-clone each payload on
    // every pointer move, which is expensive for freehand strokes.
    let applied = st.drag.move_applied.get_untracked();
    let step = Point::new(dx - applied.x, dy - applied.y);
    if step.x != 0.0 || step.y != 0.0 {
        props.scene.update(|s| {
            // Borrow the originals instead of cloning the whole drag snapshot;
            // this carries both the selected elements and any doubly-bound
            // connectors whose shapes move together.
            st.drag.drag_originals.with(|originals| {
                for orig in originals {
                    s.translate_element(orig.id(), step.x, step.y);
                }
                refresh_bound_connectors(s, originals);
            });
        });
        st.drag.move_applied.set(Point::new(dx, dy));
    }

    // Guides are usually empty; only notify the overlay when they change.
    if st.drag.smart_guides.with(|current| *current != next_guides) {
        st.drag.smart_guides.set(next_guides);
    }
}

/// Move the viewport camera and the active selection together by `(scroll_dx, scroll_dy)`.
/// This keeps the moving shape pinned under the cursor while the camera auto-scrolls across the canvas.
pub(crate) fn translate_moving_shape_and_camera(
    st: &mut CanvasState,
    props: &mut CanvasInputs,
    scroll_dx: f64,
    scroll_dy: f64,
) {
    if scroll_dx == 0.0 && scroll_dy == 0.0 {
        return;
    }

    // 1. Update camera viewport
    props.viewport.update(|v| {
        v.offset_x += scroll_dx;
        v.offset_y += scroll_dy;
    });

    // 2. Translate selected shapes (and doubly-bound connectors) in scene
    props.scene.update(|s| {
        st.drag.drag_originals.with(|originals| {
            for orig in originals {
                s.translate_element(orig.id(), scroll_dx, scroll_dy);
            }
            refresh_bound_connectors(s, originals);
        });
    });

    // 3. Shift interaction origins and reference points (preserving drag_originals for Escape cancel)
    st.drag.moving_anchor.update(|a| {
        if let Some(pt) = a {
            *a = Some(Point::new(pt.x + scroll_dx, pt.y + scroll_dy));
        }
    });
    st.drag.drag_bounds.update(|b| {
        if let Some(rect) = b {
            *b = Some(Rect::new(
                rect.x + scroll_dx,
                rect.y + scroll_dy,
                rect.w,
                rect.h,
            ));
        }
    });
    st.drag.smart_guide_frame.update(|frame| {
        if let Some(f) = frame {
            *frame = Some(f.translated(scroll_dx, scroll_dy));
        }
    });
    if let Some(last) = st.drag.last_world.get_untracked() {
        st.drag
            .last_world
            .set(Some(Point::new(last.x + scroll_dx, last.y + scroll_dy)));
    }
    props.cursor_world.update(|w| {
        w.x += scroll_dx;
        w.y += scroll_dy;
    });
    let excluded_ids: Vec<ElementId> = st
        .drag
        .drag_originals
        .with_untracked(|originals| originals.iter().map(Element::id).collect());
    capture_smart_guide_targets(st, props, &excluded_ids);
}

/// Move the drag's world-space reference points by a viewport pan delta.
pub(crate) fn shift_interaction_origin(st: &mut CanvasState, dx: f64, dy: f64) {
    let Some(old_anchor) = st.drag.moving_anchor.get() else {
        return;
    };
    let anchor = Point::new(old_anchor.x + dx, old_anchor.y + dy);
    st.drag.moving_anchor.set(Some(anchor));
    if let Some(last) = st.drag.last_world.get() {
        st.drag
            .last_world
            .set(Some(Point::new(last.x + dx, last.y + dy)));
    }
    // Rotation tracks the pointer angle around the drag bounds centre, so the
    // stored start angle must move by the same angular offset.
    if let (Some(angle), Some(b)) = (st.drag.drag_angle.get(), st.drag.drag_bounds.get()) {
        let cx = b.x + b.w / 2.0;
        let cy = b.y + b.h / 2.0;
        let before = (old_anchor.y - cy).atan2(old_anchor.x - cx);
        let after = (anchor.y - cy).atan2(anchor.x - cx);
        st.drag.drag_angle.set(Some(angle + after - before));
    }
}

/// Reset all drag-tracking signals to their default (no-op) values.
#[inline]
pub(crate) fn clear_drag_state(st: &mut CanvasState) {
    st.drag.moving_anchor.set(None);
    st.drag.drag_action.set(None);
    st.drag.drag_bounds.set(None);
    st.drag.drag_angle.set(None);
    st.drag.overlay_freeze.set(None);
    st.drag.rotation_delta.set(0.0);
    st.drag.last_world.set(None);
    st.drag.move_applied.set(Point::default());
    st.drag.drag_originals.set(Vec::new());
    st.drag.hovered_handle.set(None);
    st.drag.smart_guides.set(SmartGuideState::default());
    st.drag.smart_guide_targets.set(Vec::new());
    st.drag.smart_guide_frame.set(None);
    st.drag.pending_shift_toggle.set(None);
    st.drag.quick_clone_ids.set(None);
    st.select_anchor.set(None);
}

/// Abort an in-progress selection drag (move / resize / rotate / path point)
/// or marquee: restore the captured originals, seal the drag's journal entry
/// (which collapses to nothing when the originals were restored), and clear
/// all drag state so pointer-up cannot re-apply anything.
pub(crate) fn cancel_drag(st: &mut CanvasState, props: &mut CanvasInputs) {
    let action = st.drag.drag_action.get_untracked();
    if let Some((cloned_ids, orig_ids)) = st.drag.quick_clone_ids.get_untracked() {
        props.scene.update(|s| s.remove_elements(&cloned_ids));
        st.selected_ids.set(orig_ids);
        (props.discard_snapshot)();
        clear_drag_state(st);
        return;
    }
    let originals = st.drag.drag_originals.get_untracked();
    if !originals.is_empty() {
        props.scene.update(|s| {
            for orig in &originals {
                if let Some(mut el) = s.element_by_id_mut(orig.id()) {
                    *el = orig.clone();
                }
            }
            refresh_bound_connectors(s, &originals);
        });
    }
    // A still-pending PathMidpoint has not pushed a snapshot yet; every other
    // action pushed exactly one when the drag began.
    if !matches!(action, None | Some(DragOperation::PathMidpoint(_))) {
        (props.discard_snapshot)();
    }
    clear_drag_state(st);
}
