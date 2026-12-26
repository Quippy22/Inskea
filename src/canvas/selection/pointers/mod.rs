mod double_click;
mod drag_ops;
mod hit_test;
mod path_drag;
#[cfg(test)]
mod tests;

pub(crate) use double_click::handle_text_double_click;
pub(crate) use drag_ops::{
    begin_placement_move, cancel_drag, clear_drag_state, shift_interaction_origin,
    translate_moving_shape_and_camera,
};

use super::MIN_DRAG_DIST;
use crate::canvas::smart_guides::SmartGuideState;
use crate::canvas::state::{CanvasInputs, CanvasState, DragOperation};
use crate::model::elements::{Connector, PathPoints};
use crate::model::interaction::{CLICK_MARGIN, HIT_MARGIN};
use crate::model::selection::{expand_ids, normalize_ids, toggle_ids};
use crate::model::{ElementId, Point, Rect};
use leptos::{
    ev, SignalGet, SignalGetUntracked, SignalSet, SignalUpdate, SignalWith, SignalWithUntracked,
};

/// World units covered by one screen pixel at the current zoom.
#[inline]
pub(super) fn world_per_px(props: &CanvasInputs) -> f64 {
    props.viewport.get_untracked().world_per_px()
}

/// Select or Shift-toggle the topmost element under the pointer.
/// Without Shift, also starts an immediate move drag on the newly selected element.
#[inline]
fn handle_element_selection(world: Point, st: &mut CanvasState, props: &CanvasInputs) -> bool {
    let Some(id) = props
        .scene
        .with(|scene| scene.hit_test_topmost_unlocked(world, HIT_MARGIN))
    else {
        return false;
    };

    let editing_group = st.group_editing.get();
    if let Some(group_id) = editing_group {
        let is_member = props.scene.with(|s| {
            s.group_containing(id)
                .is_some_and(|group| group.id == group_id)
        });
        if !is_member {
            st.group_editing.set(None);
        }
    }

    let shift = st.shift_pressed.get();
    if st.group_editing.get().is_some() {
        select_and_begin_move(world, st, props, &[id], shift);
        return true;
    }

    let expanded = props.scene.with(|s| expand_ids(s, &[id]));
    select_and_begin_move(world, st, props, &expanded, shift);
    true
}

/// Apply the selection change for a press on `target` and start the move drag.
/// Shift toggles selection as usual, except on an already selected element:
/// there the toggle is deferred to pointer-up so a Shift-drag moves the
/// selection (with snapping) instead of deselecting the grabbed element.
fn select_and_begin_move(
    world: Point,
    st: &mut CanvasState,
    props: &CanvasInputs,
    target: &[ElementId],
    shift: bool,
) {
    let current = st.selected_ids.get();
    let ids = props.scene.with_untracked(|s| normalize_ids(s, &current));
    let moving = if shift && target.iter().all(|id| ids.contains(id)) {
        st.drag.pending_shift_toggle.set(Some(target.to_vec()));
        ids
    } else {
        let next = if shift {
            toggle_ids(&ids, target)
        } else {
            target.to_vec()
        };
        st.selected_ids.set(next.clone());
        next
    };
    let els = props.scene.with_untracked(|s| s.elements_for_ids(&moving));
    if st.alt_pressed.get_untracked() && !shift && !els.is_empty() {
        let groups = props.scene.with_untracked(|s| s.groups_for_ids(&moving));
        (props.push_snapshot)();
        let mut cloned_ids = Vec::new();
        props.scene.update(|s| {
            cloned_ids = crate::edit_ops::insert_elements(s, els, &groups, 0.0, 0.0);
        });
        if !cloned_ids.is_empty() {
            st.selected_ids.set(cloned_ids.clone());
            st.drag
                .quick_clone_ids
                .set(Some((cloned_ids.clone(), moving)));
            drag_ops::begin_placement_move(world, st, props, &cloned_ids);
            return;
        }
        (props.discard_snapshot)();
        return;
    }
    drag_ops::begin_move_drag(world, st, props, els, &moving);
}

/// Finish a marquee drag-select: select all elements fully inside the dragged rect.
#[inline]
fn complete_marquee_selection(world: Point, st: &mut CanvasState, props: &mut CanvasInputs) {
    if let Some(anchor) = st.select_anchor.get() {
        let dx = world.x - anchor.x;
        let dy = world.y - anchor.y;
        if dx.hypot(dy) >= MIN_DRAG_DIST {
            let rx = anchor.x.min(world.x);
            let ry = anchor.y.min(world.y);
            let rw = (world.x - anchor.x).abs();
            let rh = (world.y - anchor.y).abs();
            let normalized = props.scene.with(|scene| {
                let contained = scene.elements_contained_in(Rect::new(rx, ry, rw, rh));
                let expanded = expand_ids(scene, &contained);
                normalize_ids(scene, &expanded)
            });
            st.selected_ids.set(normalized);
        }
        st.select_anchor.set(None);
    }
}

pub fn select_pointer_down(
    detail: u32,
    world: Point,
    st: &mut CanvasState,
    props: &mut CanvasInputs,
) {
    st.drag.overlay_freeze.set(None);
    st.drag.rotation_delta.set(0.0);
    st.drag.smart_guides.set(SmartGuideState::default());

    if double_click::handle_group_member_double_click(detail, world, st, props) {
        return;
    }

    let ids = st.selected_ids.get();
    let scene = props.scene;
    let selected_els = if ids.is_empty() {
        Vec::new()
    } else {
        scene.with(|scene| scene.elements_for_ids(&ids))
    };

    let mut single_path = false;
    let has_locked = selected_els.iter().any(|el| el.data().locked);
    if ids.len() == 1 && !has_locked {
        if let Some(el) = selected_els.first() {
            if hit_test::handle_chart_value_hit(world, st, props, el)
                || hit_test::handle_path_point_hit(world, st, props, el)
                || hit_test::handle_path_move_icon(world, st, props, el)
            {
                return;
            }
            single_path = el.path_points().is_some();
        }
    }

    if !ids.is_empty()
        && !has_locked
        && !single_path
        && hit_test::handle_selection_handles(world, st, props, &ids, &selected_els)
    {
        return;
    }

    if handle_element_selection(world, st, props) {
        return;
    }

    if scene.with(|s| s.point_inside_any_element(world, CLICK_MARGIN)) {
        st.group_editing.set(None);
        if !st.shift_pressed.get() {
            st.selected_ids.set(Vec::new());
        }
        return;
    }

    st.group_editing.set(None);
    st.selected_ids.set(Vec::new());
    st.select_anchor.set(Some(world));
}

pub fn select_pointer_move(
    world: Point,
    _ev: &ev::PointerEvent,
    st: &mut CanvasState,
    props: &mut CanvasInputs,
) {
    if st.drag.moving_anchor.get_untracked().is_none() {
        let hovered = hit_test::detect_hovered_handle(world, st, props);
        // Only notify when it actually changed: setting the signal on every
        // move re-runs the cursor effect and downstream work for nothing.
        if st.drag.hovered_handle.with_untracked(|h| *h != hovered) {
            st.drag.hovered_handle.set(hovered);
        }
    }

    if let Some(anchor) = st.drag.moving_anchor.get_untracked() {
        match st.drag.drag_action.get_untracked() {
            Some(DragOperation::Resize(_)) => drag_ops::do_resize(world, st, props),
            Some(DragOperation::Rotate) => drag_ops::do_rotate(world, st, props),
            Some(DragOperation::PathPoint(idx)) => {
                path_drag::do_path_point_drag(world, st, props, idx)
            }
            Some(DragOperation::PathMidpoint(i)) => {
                path_drag::do_path_midpoint_drag(world, st, props, i)
            }
            Some(DragOperation::CurveBend) => {
                path_drag::do_route_handle_drag(world, st, props, Connector::set_curve_bend)
            }
            Some(DragOperation::ElbowSection(section)) => {
                path_drag::do_elbow_drag(world, st, props, section)
            }
            Some(DragOperation::ChartValue(idx)) => {
                drag_ops::do_chart_value_drag(world, anchor, st, props, idx)
            }
            _ => drag_ops::do_move(world, anchor, st, props),
        }
    }
}

pub fn select_pointer_up(
    _ev: &ev::PointerEvent,
    world: Point,
    st: &mut CanvasState,
    props: &mut CanvasInputs,
) {
    if st.drag.moving_anchor.get().is_some() {
        let drag_action = st.drag.drag_action.get();

        if let Some(DragOperation::PathPoint(idx)) = drag_action {
            path_drag::finish_path_point_drag(st, props, idx);
        }

        let travelled =
            st.drag.moving_anchor.get().is_some_and(|anchor| {
                (world.x - anchor.x).hypot(world.y - anchor.y) >= MIN_DRAG_DIST
            });
        if matches!(drag_action, Some(DragOperation::Move)) && !travelled {
            if let Some((cloned_ids, orig_ids)) = st.drag.quick_clone_ids.get_untracked() {
                props.scene.update(|s| s.remove_elements(&cloned_ids));
                st.selected_ids.set(orig_ids);
                (props.discard_snapshot)();
                clear_drag_state(st);
                return;
            }
            finish_shift_click(st, props);
        }

        // Alt grid-snapping and Shift smart guides both apply live while the
        // pointer moves (see `do_move` / `do_path_point_drag`), so nothing is
        // re-applied here.
        clear_drag_state(st);
        return;
    }

    complete_marquee_selection(world, st, props);
}

/// Finish a press that never became a drag. If the press was a Shift grab of an
/// already selected element, undo the sub-threshold offset and toggle it out of
/// the selection: Shift-click keeps toggling, only Shift-drags move.
fn finish_shift_click(st: &mut CanvasState, props: &mut CanvasInputs) {
    let Some(target) = st.drag.pending_shift_toggle.get() else {
        return;
    };
    let originals = st.drag.drag_originals.get();
    props.scene.update(|s| {
        for orig in &originals {
            if let Some(mut el) = s.element_by_id_mut(orig.id()) {
                *el = orig.clone();
            }
        }
        drag_ops::refresh_bound_connectors(s, &originals);
    });
    (props.discard_snapshot)();
    if st.shift_pressed.get() {
        let current = st.selected_ids.get();
        let ids = props.scene.with_untracked(|s| normalize_ids(s, &current));
        st.selected_ids.set(toggle_ids(&ids, &target));
    }
}
