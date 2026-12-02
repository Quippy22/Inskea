use super::modes;
use super::state::{CanvasInputs, CanvasMode, CanvasState, DragOperation};
use super::{DASH_PREVIEW, MIN_DRAG_DIST};
use crate::model::elements::connector::SNAP_SCREEN_PX;
use crate::model::{Element, FramePreset, Point, Render, UpdateDrag};
use crate::ui::dock::Tool;
use leptos::*;

/// Reactive preview of the element currently being drawn.
///
/// Only shown when `canvas_mode == Draw` and the drag has exceeded
/// `MIN_DRAG_DIST`. Freehand elements are excluded (they are built
/// incrementally in `on_pointer_move` and don't need a preview).
pub(super) fn drawing_preview_overlay(
    st: CanvasState,
    props: CanvasInputs,
) -> impl Fn() -> Option<View> {
    move || {
        if props.canvas_mode.get() != CanvasMode::Draw {
            return None;
        }
        let state = st.drawing.get()?;
        if state.tool == Tool::Freehand {
            return None;
        }
        let world = props.cursor_world.get();
        let shift = st.shift_pressed.get();
        let anchor = Point::from(state.anchor);
        let (end, end_binding) = if modes::snaps_to_shapes(state.tool) {
            modes::snap_draw_point(world, &props)
        } else {
            (world, None)
        };
        let is_preset_frame = state.tool == Tool::Frame
            && props.default_frame_style.get().preset != FramePreset::Freehand;
        if (end.x - anchor.x).hypot(end.y - anchor.y) < MIN_DRAG_DIST && !is_preset_frame {
            return None;
        }
        let mut el = modes::build_drag_element(
            state.tool,
            anchor,
            end,
            props.default_style.get().stroke_color,
            shift,
            props.default_connector_variant.get(),
            state.start_binding,
            end_binding,
        );
        modes::apply_draw_style(&mut el, &props);
        if let Element::Frame(frame) = &mut el {
            if frame.preset != FramePreset::Freehand {
                frame.update_drag(end, anchor, shift, 1.0);
            }
        }
        Some(
            view! { <g stroke-dasharray=DASH_PREVIEW>{el.render(props.viewport.get().zoom)}</g> }
                .into_view(),
        )
    }
}

/// Connection points of the shape near the cursor, shown while a line-like
/// tool is active. The nearest point rings larger so the pull is obvious
/// before the pointer is released.
pub(super) fn connection_points_overlay(
    st: CanvasState,
    props: CanvasInputs,
) -> impl Fn() -> Option<View> {
    move || {
        let drawing = props.canvas_mode.get() == CanvasMode::Draw
            && modes::snaps_to_shapes(props.selected_tool.get());
        let dragging_connector = st
            .drag
            .drag_action
            .get()
            .is_some_and(|action| matches!(action, DragOperation::PathPoint(_)))
            && props.scene.with_untracked(|scene| {
                props
                    .selected_ids
                    .get_untracked()
                    .first()
                    .and_then(|&id| {
                        scene.with_element(id, |el, _| {
                            matches!(el, Element::Line(_) | Element::Connector(_))
                        })
                    })
                    .unwrap_or(false)
            });
        if !drawing && !dragging_connector {
            return None;
        }
        let world = props.cursor_world.get();
        let zoom = props.viewport.get().zoom.max(0.01);
        let threshold = SNAP_SCREEN_PX / zoom;
        let accent = props.settings.get().theme.accent();
        props.scene.with(|scene| {
            let (_, points, highlight) = scene.connection_guide_at(world, threshold)?;
            let dots = points
                .iter()
                .enumerate()
                .map(|(index, point)| {
                    let active = highlight == Some(index);
                    let radius = if active { 5.0 } else { 3.0 };
                    let fill = if active { accent } else { "none" };
                    view! {
                        <circle
                            cx=point.x
                            cy=point.y
                            r=radius
                            fill=fill
                            stroke=accent
                            stroke-width="1.5"
                            pointer-events="none"
                        />
                    }
                    .into_view()
                })
                .collect_view();
            Some(view! { <g>{dots}</g> }.into_view())
        })
    }
}
