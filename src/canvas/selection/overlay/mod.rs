mod bbox;
mod path;

use super::utils::{stroke_radius, ROTATE_HANDLE_OFFSET_PX, SELECT_PADDING_PX};
use super::DASH_PREVIEW;
use crate::canvas::settings::CanvasSettings;
use crate::canvas::viewport::Viewport;
use crate::model::elements::PathPoints;
use crate::model::interaction::{layout_bounds, visual_bounds, visual_envelope};
use crate::model::{Element, ElementId, Point, Rect, Scene};
use leptos::*;

pub fn selection_preview_overlay(
    select_anchor: RwSignal<Option<Point>>,
    cursor_world: RwSignal<Point>,
    settings: RwSignal<CanvasSettings>,
) -> impl Fn() -> Option<View> {
    let accent_memo = create_memo(move |_| settings.with(|s| s.theme.accent()));
    move || {
        let anchor = select_anchor.get()?;
        let world = cursor_world.get();
        let x = anchor.x.min(world.x);
        let y = anchor.y.min(world.y);
        let w = (world.x - anchor.x).abs();
        let h = (world.y - anchor.y).abs();
        if w < 1.0 || h < 1.0 {
            return None;
        }
        let hex = accent_memo.get();
        Some(
            view! {
                <rect
                    x=x
                    y=y
                    width=w
                    height=h
                    fill=format!("{}33", hex)
                    stroke=hex
                    stroke-width="1"
                    stroke-dasharray=DASH_PREVIEW
                    vector-effect="non-scaling-stroke"
                    pointer-events="none"
                />
            }
            .into_view(),
        )
    }
}

pub fn selection_handle_overlay(
    selected_ids: RwSignal<Vec<ElementId>>,
    scene: RwSignal<Scene>,
    overlay_freeze: RwSignal<Option<Rect>>,
    rotation_delta: RwSignal<f64>,
    settings: RwSignal<CanvasSettings>,
    viewport: RwSignal<Viewport>,
    editing_id: RwSignal<Option<ElementId>>,
) -> impl Fn() -> Option<View> {
    // Memoize world_per_px and theme so pure viewport pans or unrelated settings
    // edits do not rebuild handle SVG DOM.
    let wpx_memo = create_memo(move |_| viewport.with(|vp| vp.world_per_px()));
    let theme_memo = create_memo(move |_| settings.with(|s| s.theme));
    move || {
        if editing_id.with(Option::is_some) {
            return None;
        }
        selected_ids.with(|ids| {
            if ids.is_empty() {
                return None;
            }
            let theme = theme_memo.get();
            let wpx = wpx_memo.get();
            // `with` instead of `get`: the overlay re-runs on every scene change
            // (including each drag step) and must not clone the document.
            scene.with(|s| {
                let hex = theme.accent();
                let fill = theme.canvas();
                let frozen = overlay_freeze.get();

                // A single selection is the common case and also the expensive one
                // to clone (a freehand drag would deep-copy every point on each
                // frame). Read it in place and place the overlay through the same
                // chunk-origin transform the scene uses. The frozen frame is in
                // world space, so shift it into the element's local frame.
                if let [id] = ids[..] {
                    return Some(
                        s.with_element(id, |el, origin| {
                            let els = std::slice::from_ref(el);
                            let frozen = frozen
                                .map(|fb| Rect::new(fb.x - origin.x, fb.y - origin.y, fb.w, fb.h));
                            let content = selection_overlay_content(
                                ids,
                                els,
                                hex,
                                fill,
                                wpx,
                                frozen,
                                rotation_delta,
                            );
                            if origin.x == 0.0 && origin.y == 0.0 {
                                content
                            } else {
                                view! {
                                    <g transform=format!("translate({} {})", origin.x, origin.y)>
                                        {content}
                                    </g>
                                }
                                .into_view()
                            }
                        })
                        .unwrap_or_else(|| {
                            selection_overlay_content(
                                ids,
                                &[],
                                hex,
                                fill,
                                wpx,
                                frozen,
                                rotation_delta,
                            )
                        }),
                    );
                }

                Some(multi_selection_overlay_content(
                    ids,
                    s,
                    hex,
                    wpx,
                    frozen,
                    rotation_delta,
                ))
            })
        })
    }
}

/// Handles and wireframe boxes for a multi-element selection, borrowing each
/// element in place from `scene` to avoid per-frame element clones during
/// multi-select drags and transforms.
fn multi_selection_overlay_content(
    ids: &[ElementId],
    scene: &Scene,
    hex: &'static str,
    wpx: f64,
    frozen: Option<Rect>,
    rotation_delta: RwSignal<f64>,
) -> View {
    let mut union_bounds: Option<Rect> = None;
    let mut max_stroke_radius = 0.0_f64;
    let mut individual_boxes = Vec::with_capacity(ids.len());

    for &id in ids {
        scene.with_element(id, |el, origin| {
            let sr = stroke_radius(el);
            max_stroke_radius = max_stroke_radius.max(sr);
            if frozen.is_none() {
                let env = visual_envelope(el);
                let world_env = Rect::new(env.x + origin.x, env.y + origin.y, env.w, env.h);
                union_bounds = Some(match union_bounds {
                    Some(acc) => acc.union(&world_env),
                    None => world_env,
                });
            }
            if el.path_points().is_none() {
                let b = visual_bounds(el);
                let world_b = Rect::new(b.x + origin.x, b.y + origin.y, b.w, b.h);
                let pad = SELECT_PADDING_PX * wpx + sr;
                let rot = el.data().rotation;
                let pivot = (rot != 0.0).then(|| {
                    let c = layout_bounds(el).center();
                    Point::new(c.x + origin.x, c.y + origin.y)
                });
                individual_boxes.push(bbox::render_individual_box(world_b, pad, rot, pivot, hex));
            }
        });
    }

    let padding = SELECT_PADDING_PX * wpx + max_stroke_radius;
    let b = frozen
        .or(union_bounds)
        .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0))
        .padded(padding);
    let hr = 3.5 * wpx;
    let pivot = frozen.map_or_else(|| b.center(), |fb| fb.center());
    let cx = pivot.x;
    let cy = pivot.y;
    let rx = cx;
    let ry = b.y - ROTATE_HANDLE_OFFSET_PX * wpx;

    let rot = rotation_delta.get();
    let inner = bbox::render_bbox_overlay(b.x, b.y, b.w, b.h, hr, hex, wpx);
    let icons = bbox::render_move_rotate_icons(hex, cx, cy, rx, ry, wpx);

    if rot != 0.0 {
        let deg = rot.to_degrees();
        view! {
            {individual_boxes}
            <g transform=format!("rotate({} {} {})", deg, cx, cy)>
                {inner}
                {icons}
            </g>
        }
        .into_view()
    } else {
        view! {
            {individual_boxes}
            {inner}
            {icons}
        }
        .into_view()
    }
}

/// Handles, frame, and icons for the current selection, in whatever coordinate
/// frame `els` are expressed in.
#[allow(clippy::too_many_arguments)]
fn selection_overlay_content(
    ids: &[ElementId],
    els: &[Element],
    hex: &'static str,
    fill: &'static str,
    wpx: f64,
    frozen: Option<Rect>,
    rotation_delta: RwSignal<f64>,
) -> View {
    if ids.len() == 1 {
        if let Some(el) = els.first() {
            if let Some(view) = path::render_path_element_overlay(el, hex, fill, wpx) {
                return view;
            }
        }
    }

    let b = bbox::compute_padded_bounds(ids, els, frozen, wpx);
    let hr = 3.5 * wpx;
    let pivot = bbox::selection_pivot(ids, els, b, frozen);
    let cx = pivot.x;
    let cy = pivot.y;
    let rx = cx;
    let ry = b.y - ROTATE_HANDLE_OFFSET_PX * wpx;

    let rot = bbox::compute_rotation(ids, els, rotation_delta);
    let individual_boxes = bbox::render_multi_select_boxes(ids, els, hex, wpx);
    let inner = bbox::render_bbox_overlay(b.x, b.y, b.w, b.h, hr, hex, wpx);
    let icons = bbox::render_move_rotate_icons(hex, cx, cy, rx, ry, wpx);
    let chart_handles = bbox::render_chart_handles(ids, els, hex, fill, wpx);
    let frame_focus_badge = bbox::render_frame_focus_badge(ids, els, b, hex, fill, wpx);

    if rot != 0.0 {
        let deg = rot.to_degrees();
        view! {
            {individual_boxes}
            <g transform=format!("rotate({} {} {})", deg, cx, cy)>
                {inner}
                {icons}
                {chart_handles}
                {frame_focus_badge}
            </g>
        }
        .into_view()
    } else {
        view! {
            {individual_boxes}
            {inner}
            {icons}
            {chart_handles}
            {frame_focus_badge}
        }
        .into_view()
    }
}

#[cfg(test)]
mod tests {
    use super::bbox::selection_pivot;
    use super::*;
    use crate::model::elements::text::WrappedText;
    use crate::model::{ElementData, Text, TextAlign};

    #[test]
    fn text_handles_pivot_on_the_layout_centre() {
        let mut text = Text {
            data: ElementData::new(1),
            wrapped: WrappedText::new("hi"),
            align: TextAlign::Left,
        };
        text.data.width = 200.0;
        text.data.height = 24.0;
        let els = vec![Element::Text(text)];
        let box_bounds = Rect::new(0.0, 6.0, 40.0, 12.0);

        // The drawn box is the tight glyph box, not centred on the layout box
        // the glyphs actually rotate around.
        assert_eq!(
            selection_pivot(&[1], &els, box_bounds, None),
            Point::new(100.0, 12.0)
        );
        // A frozen frame (rotation drag in progress) keeps its own centre.
        let frozen = Rect::new(0.0, 0.0, 50.0, 50.0);
        assert_eq!(
            selection_pivot(&[1], &els, box_bounds, Some(frozen)),
            Point::new(25.0, 25.0)
        );
    }
}
