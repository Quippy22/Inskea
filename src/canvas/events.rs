use super::modes::{cancel_drawing, draw_pointer_down, draw_pointer_up};
use super::selection::{
    cancel_drag, clear_drag_state, handle_text_double_click, select_pointer_down,
    select_pointer_move, select_pointer_up, shift_interaction_origin,
    translate_moving_shape_and_camera,
};
use super::state::{hit_and_erase, CanvasInputs, CanvasMode, CanvasState, DragOperation};
use super::{MIN_DRAG_DIST, ZOOM_FACTOR, ZOOM_MAX, ZOOM_MIN};
use crate::model::{Element, Point, Rect, UpdateDrag};
use crate::ui::dock::Tool;
use leptos::ev;
use leptos::*;
use std::rc::Rc;

/// Pan the viewport by the pointer delta since the last pan anchor.
pub(super) fn pan_viewport(ev: &ev::PointerEvent, st: &mut CanvasState, props: &mut CanvasInputs) {
    if let Some((ax, ay)) = st.pan_anchor.get_untracked() {
        let dx = ev.client_x() as f64 - ax;
        let dy = ev.client_y() as f64 - ay;
        let zoom = props.viewport.get_untracked().zoom;
        props.viewport.update(|vp| {
            vp.offset_x -= dx / vp.zoom;
            vp.offset_y -= dy / vp.zoom;
        });
        // A temporary pan moves the world under the pointer. Shift the drag
        // origins with it so resuming does not snap a moving, resizing, or
        // rotating selection back by the pan distance.
        if st.temporary_pan.get_untracked() {
            shift_interaction_origin(st, -dx / zoom, -dy / zoom);
        }
        st.pan_anchor
            .set(Some((ev.client_x() as f64, ev.client_y() as f64)));
    }
}

/// Continuous animation frame loop for edge follow when moving a shape.
/// Keeps scrolling the viewport and moving the shape together while the cursor or shape
/// remains at/past the edge or in the grace space, until the user moves away or releases.
pub(super) fn start_edge_follow_loop(
    mut st: CanvasState,
    mut props: CanvasInputs,
    running: RwSignal<bool>,
) {
    leptos::leptos_dom::helpers::request_animation_frame(move || {
        let is_moving = st.drag.moving_anchor.get_untracked().is_some()
            && matches!(
                st.drag.drag_action.get_untracked(),
                Some(DragOperation::Move) | None
            );
        if !is_moving {
            running.set(false);
            return;
        }

        let ss = st.screen_size.get_untracked();
        let (cx, cy) = props.cursor_screen.get_untracked();
        let cursor_screen = Point::new(cx, cy);
        let vp = props.viewport.get_untracked();
        let shape_bounds = st.drag.drag_bounds.get_untracked().map(|b| {
            let applied = st.drag.move_applied.get_untracked();
            Rect::new(b.x + applied.x, b.y + applied.y, b.w, b.h)
        });

        if let Some(delta) =
            crate::canvas::viewport::edge_follow_delta(cursor_screen, ss, shape_bounds, vp)
        {
            translate_moving_shape_and_camera(&mut st, &mut props, delta.x, delta.y);
        }

        start_edge_follow_loop(st, props, running);
    });
}

fn allows_double_click_text_edit(mode: CanvasMode, tool: Tool) -> bool {
    matches!(mode, CanvasMode::Pan | CanvasMode::Select)
        || (mode == CanvasMode::Draw && tool == Tool::Text)
}

/// Dispatch a pointer-down event to the handler for the active canvas mode.
fn route_pointer_down(
    detail: u32,
    client: (f64, f64),
    mode: CanvasMode,
    world: Point,
    st: &mut CanvasState,
    props: &mut CanvasInputs,
) {
    // Crop export owns the pointer while armed, even if the eraser is on.
    if props.export_crop_active.get_untracked() {
        st.select_anchor.set(Some(world));
        st.drag.last_world.set(Some(world));
        return;
    }

    if mode == CanvasMode::Erase {
        (props.push_snapshot)();
        st.erasing.set(true);
        hit_and_erase(world, props.scene);
        return;
    }

    if detail >= 2
        && allows_double_click_text_edit(mode, props.selected_tool.get_untracked())
        && handle_text_double_click(detail, world, st, props)
    {
        props.canvas_mode.set(CanvasMode::Select);
        return;
    }

    match mode {
        CanvasMode::Pan => {
            st.pan_anchor.set(Some(client));
        }
        CanvasMode::Select => {
            select_pointer_down(detail, world, st, props);
        }
        CanvasMode::Draw => {
            draw_pointer_down(world, st, props);
        }
        CanvasMode::Erase => {}
    }
}

/// Register Shift/Alt modifier tracking, `Ctrl+T` embedded-text editing,
/// and `Escape` cancellation listeners on `window`.
pub(super) fn register_keyboard_listeners(
    st: CanvasState,
    props: CanvasInputs,
    shortcuts_open: RwSignal<bool>,
) {
    let _ = window_event_listener(ev::keydown, {
        let sp = st.shift_pressed;
        let ap = st.alt_pressed;
        move |ev: ev::KeyboardEvent| {
            if ev.key() == "Shift" {
                sp.set(true);
            }
            if ev.key() == "Alt" {
                ap.set(true);
            }
        }
    });
    let _ = window_event_listener(ev::keyup, {
        let sp = st.shift_pressed;
        let ap = st.alt_pressed;
        move |ev: ev::KeyboardEvent| {
            if ev.key() == "Shift" {
                sp.set(false);
            }
            if ev.key() == "Alt" {
                ap.set(false);
            }
        }
    });
    let _ = window_event_listener(ev::blur, {
        let sp = st.shift_pressed;
        let ap = st.alt_pressed;
        move |_| {
            sp.set(false);
            ap.set(false);
        }
    });
    #[cfg(target_arch = "wasm32")]
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        use wasm_bindgen::JsCast;
        let sp = st.shift_pressed;
        let ap = st.alt_pressed;
        let cb = wasm_bindgen::closure::Closure::wrap(Box::new(move |_ev: web_sys::Event| {
            sp.set(false);
            ap.set(false);
        }) as Box<dyn FnMut(web_sys::Event)>)
        .into_js_value();
        let _ = doc.add_event_listener_with_callback("visibilitychange", cb.unchecked_ref());
        on_cleanup(move || {
            let _ = doc.remove_event_listener_with_callback("visibilitychange", cb.unchecked_ref());
        });
    }

    // Ctrl+T: open text / embedded-label editor on the selected or hovered element.
    {
        let props = props.clone();
        let scene = props.scene;
        let _ = window_event_listener(ev::keydown, move |ev: ev::KeyboardEvent| {
            if !(ev.ctrl_key() || ev.meta_key()) || !matches!(ev.key().as_str(), "t" | "T") {
                return;
            }
            if st.text_edit.editing_id.with_untracked(Option::is_some)
                || st.chart_editing_id.with_untracked(Option::is_some)
                || shortcuts_open.get_untracked()
                || props.modal_open.get_untracked()
                || props.export_crop_active.get_untracked()
            {
                return;
            }
            let target_id = st.selected_ids.with_untracked(|ids| {
                if ids.len() == 1 {
                    Some(ids[0])
                } else if ids.is_empty() {
                    let cursor = props.cursor_world.get_untracked();
                    let margin = crate::model::interaction::CLICK_MARGIN;
                    scene.with_untracked(|scene| scene.hit_test_topmost(cursor, margin))
                } else {
                    None
                }
            });
            let Some(id) = target_id else {
                return;
            };
            let edit_target = scene.with_untracked(|scene| {
                scene
                    .with_element(id, |element, _| match element {
                        Element::Text(text_elem) => {
                            Some((false, false, text_elem.wrapped.raw.to_string()))
                        }
                        element if element.supports_embedded_text() => {
                            let is_new = element.data().embedded_text.is_none();
                            let text = element
                                .data()
                                .embedded_text
                                .as_ref()
                                .map(|label| label.wrapped.raw.to_string())
                                .unwrap_or_default();
                            Some((true, is_new, text))
                        }
                        _ => None,
                    })
                    .flatten()
            });

            if let Some((embedded, is_new, text)) = edit_target {
                ev.prevent_default();
                st.text_edit.begin(id, embedded, is_new, text);
                st.selected_ids.set(vec![id]);
                props.canvas_mode.set(CanvasMode::Select);
            }
        });
    }

    // Esc: cancel the most recent interaction, in priority order.
    let _ = window_event_listener(ev::keydown, move |ev: ev::KeyboardEvent| {
        if ev.key() != "Escape" || ev.default_prevented() {
            return;
        }
        if st.text_edit.editing_id.with_untracked(Option::is_some) {
            return;
        }
        if st.chart_editing_id.with_untracked(Option::is_some) {
            st.chart_editing_id.set(None);
            return;
        }
        if props.export_crop_active.get_untracked() {
            props.export_crop_active.set(false);
            props.on_crop_export.set(None);
            st.select_anchor.set(None);
            st.drag.last_world.set(None);
            return;
        }
        if st.is_placing.get_untracked() {
            st.is_placing.set(false);
            let ids = st.selected_ids.get_untracked();
            props.scene.update(|s| {
                s.remove_elements(&ids);
                s.clear_pending();
            });
            st.selected_ids.set(Vec::new());
            let mut st_mut = st;
            clear_drag_state(&mut st_mut);
            return;
        }
        if st.drawing.with_untracked(Option::is_some) {
            let mut st_mut = st;
            let mut props_mut = props.clone();
            cancel_drawing(&mut st_mut, &mut props_mut);
            return;
        }
        if st.drag.drag_action.with_untracked(Option::is_some)
            || st.drag.moving_anchor.with_untracked(Option::is_some)
            || st.drag.pending_shift_toggle.with_untracked(Option::is_some)
            || st.select_anchor.with_untracked(Option::is_some)
        {
            let mut st_mut = st;
            let mut props_mut = props.clone();
            cancel_drag(&mut st_mut, &mut props_mut);
            return;
        }
        if let Some(group_id) = st.group_editing.get_untracked() {
            let group_members = props.scene.with_untracked(|scene| {
                scene
                    .groups
                    .iter()
                    .find(|group| group.id == group_id)
                    .map(|group| group.members.clone())
            });
            st.group_editing.set(None);
            if let Some(group_members) = group_members {
                st.selected_ids.set(group_members);
            }
            return;
        }
        if !st.selected_ids.with_untracked(Vec::is_empty) {
            st.selected_ids.set(Vec::new());
            return;
        }
        props.canvas_mode.set(CanvasMode::Pan);
    });
}

fn update_cursor_world(ev: &ev::PointerEvent, st: CanvasState, props: &CanvasInputs) -> Point {
    let screen = Point::new(ev.client_x() as f64, ev.client_y() as f64);
    let world = props
        .viewport
        .get_untracked()
        .screen_to_world(screen, st.screen_size.get_untracked());
    props.cursor_world.set(world);
    world
}

fn update_world(ev: &ev::PointerEvent, st: CanvasState, props: &CanvasInputs) -> Point {
    let screen = Point::new(ev.client_x() as f64, ev.client_y() as f64);
    props.cursor_screen.set((screen.x, screen.y));
    let world = props
        .viewport
        .get_untracked()
        .screen_to_world(screen, st.screen_size.get_untracked());
    props.cursor_world.set(world);
    world
}

pub(super) fn make_on_pointer_down(
    mut st: CanvasState,
    mut props: CanvasInputs,
    commit_edit: Rc<dyn Fn()>,
) -> impl FnMut(ev::PointerEvent) + 'static {
    move |ev: ev::PointerEvent| {
        if ev.button() == 0 && st.is_placing.get_untracked() {
            st.is_placing.set(false);
            clear_drag_state(&mut st);
            (props.push_snapshot)();
            return;
        }

        let editing = st.text_edit.editing_id.with_untracked(Option::is_some);
        let mode = props.canvas_mode.get_untracked();
        let world = update_world(&ev, st, &props);
        let mut detail = ev.detail() as u32;
        let client = (ev.client_x() as f64, ev.client_y() as f64);

        let now = js_sys::Date::now();
        if detail < 2 {
            if let Some((last_time, last_pos)) = st.last_pointer_down.get_untracked() {
                let elapsed = now - last_time;
                let zoom = props.viewport.get_untracked().zoom.max(0.01);
                let dist = (world.x - last_pos.x).hypot(world.y - last_pos.y) * zoom;
                if elapsed < 450.0 && dist < 12.0 {
                    detail = 2;
                }
            }
        }
        st.last_pointer_down.set(Some((now, world)));

        if let Some(svg) = st.svg_ref.get_untracked() {
            let _ = svg.set_pointer_capture(ev.pointer_id());
        }

        let is_touch = ev.pointer_type() == "touch";
        if is_touch {
            let pid = ev.pointer_id();
            let client_pt = Point::new(ev.client_x() as f64, ev.client_y() as f64);
            st.active_touches.update(|touches| {
                if let Some(existing) = touches.iter_mut().find(|(id, _)| *id == pid) {
                    existing.1 = client_pt;
                } else {
                    touches.push((pid, client_pt));
                }
            });
            if st.active_touches.with_untracked(|t| t.len() >= 2) {
                st.touch_pinching.set(true);
                st.last_touch_pinch.set(None);
                cancel_drawing(&mut st, &mut props);
                st.select_anchor.set(None);
                st.drag.last_world.set(None);
                if st.drag.moving_anchor.with_untracked(Option::is_some) {
                    cancel_drag(&mut st, &mut props);
                }
                return;
            }
        }
        if st.touch_pinching.get_untracked() {
            return;
        }

        if ev.button() == 1 {
            ev.prevent_default();
            st.temporary_pan.set(true);
            st.pan_anchor.set(Some(client));
            return;
        }

        if ev.button() != 0 {
            return;
        }

        if editing {
            commit_edit();
        }
        route_pointer_down(detail, client, mode, world, &mut st, &mut props);
    }
}

pub(super) fn make_on_pointer_move(
    mut st: CanvasState,
    mut props: CanvasInputs,
) -> impl FnMut(ev::PointerEvent) + 'static {
    move |ev: ev::PointerEvent| {
        // Snippet placement is driven once by the global window pointermove
        // listener so it works seamlessly over panels and the canvas without
        // double-running `select_pointer_move` or `cursor_screen` updates.
        if st.is_placing.get_untracked() {
            return;
        }

        let mode = props.canvas_mode.get_untracked();
        // `cursor_screen` is written once by the bubbling window pointermove
        // listener in consistent client coordinates; update only `cursor_world` here.
        let world = update_cursor_world(&ev, st, &props);

        let is_touch = ev.pointer_type() == "touch";
        if is_touch {
            let pid = ev.pointer_id();
            let client_pt = Point::new(ev.client_x() as f64, ev.client_y() as f64);
            st.active_touches.update(|touches| {
                if let Some(existing) = touches.iter_mut().find(|(id, _)| *id == pid) {
                    existing.1 = client_pt;
                }
            });
        }

        if st.touch_pinching.get_untracked()
            || (is_touch && st.active_touches.with_untracked(|t| t.len() >= 2))
        {
            st.touch_pinching.set(true);
            if let Some((p1, p2)) = st
                .active_touches
                .with_untracked(|t| (t.len() >= 2).then(|| (t[0].1, t[1].1)))
            {
                let dist = (p2.x - p1.x).hypot(p2.y - p1.y);
                let center = Point::new((p1.x + p2.x) / 2.0, (p1.y + p2.y) / 2.0);

                if let Some((last_dist, last_center)) = st.last_touch_pinch.get_untracked() {
                    if last_dist > 1.0 && dist > 1.0 {
                        let factor = dist / last_dist;
                        let ss = st.screen_size.get_untracked();
                        props.viewport.update(|vp| {
                            vp.pinch_zoom(factor, last_center, center, ss, ZOOM_MIN, ZOOM_MAX);
                        });
                    }
                }
                st.last_touch_pinch.set(Some((dist, center)));
            }
            return;
        }

        if st.temporary_pan.get_untracked() {
            pan_viewport(&ev, &mut st, &mut props);
            let _ = update_cursor_world(&ev, st, &props);
            return;
        }

        if props.export_crop_active.get_untracked() {
            st.drag.last_world.set(Some(world));
            return;
        }

        match mode {
            CanvasMode::Pan => {
                pan_viewport(&ev, &mut st, &mut props);
            }
            CanvasMode::Select => {
                select_pointer_move(world, &ev, &mut st, &mut props);
            }
            CanvasMode::Draw => {
                let freehand_target = st.drawing.with_untracked(|drawing| {
                    drawing.as_ref().and_then(|state| {
                        (state.tool == Tool::Freehand)
                            .then(|| state.element_id.map(|id| (id, Point::from(state.anchor))))
                            .flatten()
                    })
                });
                if let Some((id, anchor)) = freehand_target {
                    let zoom = props.viewport.get_untracked().zoom;
                    let shift = ev.shift_key();
                    let mut stale = false;
                    props.scene.update(|s| {
                        if let Some(mut element) = s.element_by_id_mut(id) {
                            if let Element::Freehand(fh) = &mut *element {
                                fh.update_drag(world, anchor, shift, zoom);
                            } else {
                                stale = true;
                            }
                        } else {
                            stale = true;
                        }
                    });
                    if stale {
                        st.drawing.set(None);
                    }
                }
            }
            CanvasMode::Erase => {
                if st.erasing.get_untracked() {
                    hit_and_erase(world, props.scene);
                }
            }
        }
    }
}

pub(super) fn make_on_pointer_up(
    mut st: CanvasState,
    mut props: CanvasInputs,
) -> impl FnMut(ev::PointerEvent) + 'static {
    move |ev: ev::PointerEvent| {
        if st.temporary_pan.get_untracked() {
            if ev.button() == 1 {
                st.temporary_pan.set(false);
                st.pan_anchor.set(None);
                if ev.buttons() & 1 != 0 {
                    if let Some(svg) = st.svg_ref.get_untracked() {
                        let _ = svg.set_pointer_capture(ev.pointer_id());
                    }
                }
            }
            return;
        }

        let pid = ev.pointer_id();
        let is_touch = ev.pointer_type() == "touch";
        if is_touch {
            st.active_touches.update(|touches| {
                touches.retain(|(id, _)| *id != pid);
            });
            if st.active_touches.with_untracked(|t| t.len() < 2) {
                st.last_touch_pinch.set(None);
            }
            if st.touch_pinching.get_untracked() {
                if st.active_touches.with_untracked(Vec::is_empty) {
                    st.touch_pinching.set(false);
                }
                return;
            }
        }

        if ev.button() != 0 {
            return;
        }

        if props.export_crop_active.get_untracked() {
            if let Some(anchor) = st.select_anchor.get_untracked() {
                let current = st.drag.last_world.get_untracked().unwrap_or(anchor);
                let dx = current.x - anchor.x;
                let dy = current.y - anchor.y;
                if dx.hypot(dy) >= MIN_DRAG_DIST {
                    let x = anchor.x.min(current.x);
                    let y = anchor.y.min(current.y);
                    let w = (current.x - anchor.x).abs().max(1.0);
                    let h = (current.y - anchor.y).abs().max(1.0);
                    if let Some(cb) = props.on_crop_export.get_untracked() {
                        cb(Rect::new(x, y, w, h));
                        props.on_crop_export.set(None);
                    }
                }
            }
            props.export_crop_active.set(false);
            st.select_anchor.set(None);
            st.drag.last_world.set(None);
            st.erasing.set(false);
            return;
        }

        let world = update_world(&ev, st, &props);
        match props.canvas_mode.get_untracked() {
            CanvasMode::Pan => {
                st.pan_anchor.set(None);
            }
            CanvasMode::Select => {
                select_pointer_up(&ev, world, &mut st, &mut props);
            }
            CanvasMode::Draw => {
                draw_pointer_up(&ev, world, &mut st, &mut props);
            }
            CanvasMode::Erase => {
                if st.erasing.get_untracked() {
                    hit_and_erase(world, props.scene);
                }
                st.erasing.set(false);
            }
        }
    }
}

pub(super) fn make_on_pointer_cancel(
    mut st: CanvasState,
    mut props: CanvasInputs,
) -> impl FnMut(ev::PointerEvent) + 'static {
    move |ev: ev::PointerEvent| {
        let pid = ev.pointer_id();
        if ev.pointer_type() == "touch" {
            st.active_touches.update(|touches| {
                touches.retain(|(id, _)| *id != pid);
            });
            if st.active_touches.with_untracked(|t| t.len() < 2) {
                st.last_touch_pinch.set(None);
            }
            if st.active_touches.with_untracked(Vec::is_empty) {
                st.touch_pinching.set(false);
            }
        }
        st.erasing.set(false);
        st.pan_anchor.set(None);
        st.temporary_pan.set(false);
        st.select_anchor.set(None);
        st.drag.last_world.set(None);
        if st.drag.moving_anchor.with_untracked(Option::is_some) {
            cancel_drag(&mut st, &mut props);
        }
        cancel_drawing(&mut st, &mut props);
    }
}

pub(super) fn make_on_wheel(
    st: CanvasState,
    props: CanvasInputs,
) -> impl Fn(ev::WheelEvent) + 'static {
    move |ev: ev::WheelEvent| {
        ev.prevent_default();
        let ss = st.screen_size.get_untracked();
        let screen_pos = {
            let ox = ev.offset_x() as f64;
            let oy = ev.offset_y() as f64;
            if ox != 0.0 || oy != 0.0 {
                Point::new(ox, oy)
            } else {
                let (cx, cy) = props.cursor_screen.get_untracked();
                Point::new(cx, cy)
            }
        };
        let factor = if ev.ctrl_key() {
            (-ev.delta_y() * 0.01).exp().clamp(0.5, 2.0)
        } else if ev.delta_y() < 0.0 {
            ZOOM_FACTOR
        } else {
            1.0 / ZOOM_FACTOR
        };
        props.viewport.update(|vp| {
            vp.zoom_at_point(factor, screen_pos, ss, ZOOM_MIN, ZOOM_MAX);
        });
    }
}

pub(super) fn make_on_context_menu(
    st: CanvasState,
    props: CanvasInputs,
) -> impl Fn(ev::MouseEvent) + 'static {
    move |ev: ev::MouseEvent| {
        ev.prevent_default();
        if props.canvas_mode.get_untracked() != CanvasMode::Select
            || props.export_crop_active.get_untracked()
            || props.modal_open.get_untracked()
        {
            return;
        }

        let screen = Point::new(ev.offset_x() as f64, ev.offset_y() as f64);
        let world = props
            .viewport
            .get_untracked()
            .screen_to_world(screen, st.screen_size.get_untracked());

        let hit = props.scene.with_untracked(|scene| {
            scene.hit_test_topmost(world, crate::model::interaction::HIT_MARGIN)
        });
        let Some(id) = hit else {
            return;
        };
        let already_selected = props.selected_ids.with_untracked(|ids| ids.contains(&id));
        if !already_selected {
            let ids = props.scene.with_untracked(|scene| {
                scene
                    .group_containing(id)
                    .map(|group| group.members.clone())
                    .unwrap_or_else(|| vec![id])
            });
            props.selected_ids.set(ids);
        }
        (props.on_context_menu)(ev.client_x() as f64, ev.client_y() as f64);
    }
}

pub(super) fn make_on_double_click(
    mut st: CanvasState,
    props: CanvasInputs,
) -> impl FnMut(ev::MouseEvent) + 'static {
    move |ev: ev::MouseEvent| {
        if ev.button() != 0 {
            return;
        }
        if st.text_edit.editing_id.with_untracked(Option::is_some) {
            return;
        }
        if !allows_double_click_text_edit(
            props.canvas_mode.get_untracked(),
            props.selected_tool.get_untracked(),
        ) {
            return;
        }
        let screen = Point::new(ev.client_x() as f64, ev.client_y() as f64);
        let world = props
            .viewport
            .get_untracked()
            .screen_to_world(screen, st.screen_size.get_untracked());
        if handle_text_double_click(2, world, &mut st, &props) {
            props.canvas_mode.set(CanvasMode::Select);
        }
    }
}
