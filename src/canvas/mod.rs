mod events;
mod grid;
mod modes;
mod overlays;
mod selection;
pub mod settings;
#[cfg(test)]
pub(crate) mod smart_guides;
#[cfg(not(test))]
mod smart_guides;
mod state;
mod text_edit;
mod viewport;
mod visible_cache;

pub use crate::model::interaction::combined_bounds;
pub use state::{
    CanvasInputs, CanvasMode, CropExportCallback, DefaultStyles, DragOperation, PendingPlacement,
};
pub use viewport::Viewport;

use crate::model::{ElementId, Point, Render};
use crate::ui::cursor::cursor_style;
use crate::ui::dock::Tool;
use crate::util::window_size;
use leptos::ev;
use leptos::*;
use modes::finish_freehand;
use selection::begin_placement_move;
use state::CanvasState;
use std::rc::Rc;

// ── Constants ──────────────────────────────────────────────────────────────
/// Minimum distance (world-space) a drag must travel before it is recognised as a drag
/// rather than a click. Prevents accidental element creation from tiny movements.
pub(crate) const MIN_DRAG_DIST: f64 = 3.0;

/// Multiplier applied per scroll tick when zooming in (1.1×). Zoom-out uses its reciprocal.
pub(super) const ZOOM_FACTOR: f64 = 1.1;
/// Minimum allowed zoom level (10 %).
pub(super) const ZOOM_MIN: f64 = 0.1;
/// Maximum allowed zoom level (2000 %).
pub(super) const ZOOM_MAX: f64 = 20.0;
/// `stroke-dasharray` used for in-progress draw previews and selection marquee.
pub(crate) const DASH_PREVIEW: &str = "4 2";

/// Root SVG canvas component.
///
/// Owns the full `<svg>` element and wires viewport, pointer/keyboard events,
/// text editing, and reactive overlays.
#[component]
pub fn Canvas(
    inputs: CanvasInputs,
    /// Set to the active text commit function so close handlers can flush a
    /// text edit before checking for unsaved changes.
    on_text_commit: RwSignal<Option<Rc<dyn Fn()>>>,
    shortcuts_open: RwSignal<bool>,
) -> impl IntoView {
    let st = CanvasState::new(inputs.selected_ids, inputs.chart_editing_id);
    let props = inputs;

    st.screen_size.set(window_size());
    let _ = window_event_listener(ev::resize, {
        let ss = st.screen_size;
        move |_| ss.set(window_size())
    });

    events::register_keyboard_listeners(st, props.clone(), shortcuts_open);

    let commit_edit = text_edit::make_commit_edit(
        st.text_edit,
        props.scene,
        props.push_snapshot.clone(),
        props.discard_snapshot.clone(),
        props.canvas_mode,
        props.settings,
    );
    on_text_commit.set(Some(commit_edit.clone()));

    // Focus the editing textarea whenever a text edit opens.
    {
        let editing_id = st.text_edit.editing_id;
        let textarea_ref = st.text_edit.textarea_ref;
        create_effect(move |_| {
            if editing_id.get().is_some() {
                text_edit::focus_textarea(textarea_ref);
            }
        });
    }

    // Keep the editing textarea positioned and wrapped around the typed text,
    // and pan the canvas so the caret stays on screen.
    {
        let editing_id = st.text_edit.editing_id;
        let editing_embedded = st.text_edit.editing_embedded;
        let edit_text = st.text_edit.edit_text;
        let textarea_ref = st.text_edit.textarea_ref;
        let scene = props.scene;
        let viewport = props.viewport;
        let screen_size = st.screen_size;
        create_effect(move |_| {
            if editing_id.get().is_some() {
                let _ = edit_text.get();
                let _ = viewport.get();
                let _ = screen_size.get();
                scene.with(|_| ());
                leptos::leptos_dom::helpers::request_animation_frame(move || {
                    text_edit::guide_textarea(
                        editing_id,
                        editing_embedded,
                        edit_text,
                        textarea_ref,
                        scene,
                        viewport,
                        screen_size,
                    );
                });
            }
        });
    }

    // Clear selection, cancel crop, finalise freehand, and commit active text
    // edits whenever the canvas mode or active drawing tool changes.
    {
        let props = props.clone();
        let commit_edit = commit_edit.clone();
        create_effect(move |prev: Option<(CanvasMode, Tool)>| {
            let mode = props.canvas_mode.get();
            let tool = props.selected_tool.get();
            if let Some(prev) = prev {
                if prev != (mode, tool) {
                    if props.export_crop_active.get_untracked() {
                        props.export_crop_active.set(false);
                        props.on_crop_export.set(None);
                    }
                    let mut st_mut = st;
                    let mut props_mut = props.clone();
                    if st.is_placing.get_untracked() {
                        st.is_placing.set(false);
                        selection::clear_drag_state(&mut st_mut);
                        (props.push_snapshot)();
                    } else if st.drag.drag_action.get_untracked().is_some()
                        || st.drag.moving_anchor.get_untracked().is_some()
                        || st.drag.pending_shift_toggle.get_untracked().is_some()
                    {
                        selection::cancel_drag(&mut st_mut, &mut props_mut);
                    } else {
                        selection::clear_drag_state(&mut st_mut);
                    }
                    if !st.selected_ids.get_untracked().is_empty() {
                        st.selected_ids.set(Vec::new());
                        st.group_editing.set(None);
                    }
                    finish_freehand(&mut st_mut, &mut props_mut, None);
                    if st.text_edit.editing_id.get_untracked().is_some() {
                        commit_edit();
                    }
                }
            }
            (mode, tool)
        });
    }

    // Reactively compute the CSS cursor style.
    {
        let props = props.clone();
        let cursor_theme = create_memo(move |_| props.settings.with(|s| s.theme));
        let is_panning = create_memo(move |_| st.pan_anchor.with(Option::is_some));
        create_effect(move |_| {
            let mode = props.canvas_mode.get();
            let tool = props.selected_tool.get();
            let crop = props.export_crop_active.get();
            let pan = is_panning.get();
            let handle = st.drag.drag_action.get();
            let hovered = st.drag.hovered_handle.get();
            let theme = cursor_theme.get();
            let cursor = cursor_style(mode, tool, handle, pan, crop, hovered, theme);
            if st.cursor_style.with_untracked(|cur| *cur != cursor) {
                st.cursor_style.set(cursor);
            }
        });
    }

    // Continuous edge follow while moving a shape near/past the canvas edge.
    {
        let props = props.clone();
        let edge_scroll_running = create_rw_signal(false);
        create_effect(move |_| {
            let anchor = st.drag.moving_anchor.get();
            let action = st.drag.drag_action.get();
            let is_moving = anchor.is_some() && matches!(action, Some(DragOperation::Move) | None);
            if is_moving && !edge_scroll_running.get_untracked() {
                edge_scroll_running.set(true);
                events::start_edge_follow_loop(st, props.clone(), edge_scroll_running);
            }
        });
    }

    // Interactive collection snippet placement.
    {
        let props = props.clone();
        create_effect(move |_| {
            if let Some(PendingPlacement { ids, origin }) = props.pending_placement.get() {
                props.pending_placement.set(None);
                props.canvas_mode.set(CanvasMode::Select);
                st.selected_ids.set(ids.clone());
                let mut st_mut = st;
                begin_placement_move(origin, &mut st_mut, &props, &ids);
                st.is_placing.set(true);
            }
        });
    }

    // Global pointermove listener for window cursor tracking & snippet placement.
    {
        let props = props.clone();
        let _ = window_event_listener(ev::pointermove, move |ev: ev::PointerEvent| {
            let screen = Point::new(ev.client_x() as f64, ev.client_y() as f64);
            props.cursor_screen.set((screen.x, screen.y));
            if st.is_placing.get_untracked() {
                let world = props
                    .viewport
                    .get_untracked()
                    .screen_to_world(screen, st.screen_size.get_untracked());
                props.cursor_world.set(world);
                if st.drag.moving_anchor.get_untracked().is_some() {
                    let mut st_mut = st;
                    let mut props_mut = props.clone();
                    selection::select_pointer_move(world, &ev, &mut st_mut, &mut props_mut);
                }
            }
        });
    }

    let on_pointer_down = events::make_on_pointer_down(st, props.clone(), commit_edit.clone());
    let on_pointer_move = events::make_on_pointer_move(st, props.clone());
    let on_pointer_up = events::make_on_pointer_up(st, props.clone());
    let on_pointer_cancel = events::make_on_pointer_cancel(st, props.clone());
    let on_wheel = events::make_on_wheel(st, props.clone());
    let on_context_menu = events::make_on_context_menu(st, props.clone());
    let on_double_click = events::make_on_double_click(st, props.clone());

    let view_box = {
        let viewport = props.viewport;
        let screen_size = st.screen_size;
        move || {
            let ss = screen_size.get();
            viewport.get().to_view_box(ss.x, ss.y)
        }
    };

    let visible_ids = visible_cache::create_visible_ids_memo(st, props.clone());
    let repaint_pad_style = {
        let viewport = props.viewport;
        create_memo(move |_| {
            crate::model::elements::LodTier::from_zoom(viewport.with(|vp| vp.effective_zoom()))
                .repaint_pad_style()
        })
    };
    let drawing_preview = overlays::drawing_preview_overlay(st, props.clone());
    let connection_overlay = overlays::connection_points_overlay(st, props.clone());

    let svg_ref = st.svg_ref;
    view! {
        <svg
            node_ref=svg_ref
            width="100%"
            height="100%"
            shape-rendering="geometricPrecision"
            style="display: block; user-select: none; -webkit-user-select: none; touch-action: none;"
            style:cursor=move || st.cursor_style.get()
            viewBox=view_box
            on:pointerdown=on_pointer_down
            on:pointermove=on_pointer_move
            on:pointerup=on_pointer_up
            on:pointercancel=on_pointer_cancel
            on:dblclick=on_double_click
            on:contextmenu=on_context_menu
            on:wheel=on_wheel
        >
            {grid::grid_overlay(props.settings, props.hide_center, props.viewport)}

            <g class="canvas-stage" style=move || repaint_pad_style.get()>
                {
                    let scene = props.scene;
                    let edit_text = st.text_edit.edit_text;
                    view! {
                        <For
                            each=move || visible_ids.get()
                            key=|(id, generation, revision, flags)| (*id, *generation, *revision, *flags)
                            children=move |(id, _generation, _revision, flags): (ElementId, u32, u64, u8)| {
                                let (lod, edit_mode) = visible_cache::unpack_render_flags(flags);
                                let lod_zoom = crate::model::elements::LodTier::from_u8(lod).render_zoom();
                                if edit_mode == visible_cache::EDIT_MODE_EMBEDDED {
                                    let transform = scene
                                        .with_untracked(|s| {
                                            s.with_element(id, |_, origin| {
                                                (origin.x != 0.0 || origin.y != 0.0)
                                                    .then(|| format!("translate({} {})", origin.x, origin.y))
                                            })
                                        })
                                        .flatten();
                                    return view! {
                                        <g transform=transform pointer-events="none">
                                            {move || {
                                                let text = edit_text.get();
                                                scene
                                                    .with_untracked(|s| {
                                                        s.with_element(id, |element, _| {
                                                            if text.is_empty() {
                                                                element.render_label_mask()
                                                            } else {
                                                                match crate::model::elements::embedded_text::layout_with_text(
                                                                    element,
                                                                    &text,
                                                                ) {
                                                                    Some(layout) => {
                                                                        element.render_with_label_layout(&layout)
                                                                    }
                                                                    None => element.render_label_mask(),
                                                                }
                                                            }
                                                        })
                                                    })
                                                    .unwrap_or_else(|| ().into_view())
                                            }}
                                        </g>
                                    }
                                    .into_view();
                                }

                                // Non-edited elements render directly with zero per-element memos
                                // or reactive closures.
                                let (transform, inner) = scene
                                    .with_untracked(|s| {
                                        s.with_element(id, |element, origin| {
                                            let transform = (origin.x != 0.0 || origin.y != 0.0)
                                                .then(|| format!("translate({} {})", origin.x, origin.y));
                                            (transform, element.render(lod_zoom))
                                        })
                                    })
                                    .unwrap_or_else(|| (None, ().into_view()));
                                let visibility = (edit_mode == visible_cache::EDIT_MODE_HIDDEN_TEXT)
                                    .then_some("hidden");
                                view! {
                                    <g
                                        transform=transform
                                        pointer-events="none"
                                        style:visibility=visibility
                                    >
                                        {inner}
                                    </g>
                                }
                                .into_view()
                            }
                        />
                    }
                }

                {drawing_preview}
                {connection_overlay}
                {smart_guides::guide_overlay(st.drag.smart_guides, props.viewport, props.settings)}
                {selection::selection_preview_overlay(
                    st.select_anchor,
                    props.cursor_world,
                    props.settings,
                )}
                {selection::selection_handle_overlay(
                    st.selected_ids,
                    props.scene,
                    st.drag.overlay_freeze,
                    st.drag.rotation_delta,
                    props.settings,
                    props.viewport,
                    st.text_edit.editing_id,
                )}
            </g>
        </svg>

        {text_edit::text_edit_overlay(
            st.text_edit.editing_id,
            st.text_edit.editing_embedded,
            st.text_edit.edit_text,
            st.text_edit.textarea_ref,
            props.scene,
            props.viewport,
            st.screen_size,
            commit_edit,
        )}
    }
}
