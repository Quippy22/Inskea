use super::super::utils::{
    frame_focus_badge_rect, selection_bounds, selection_padding, stroke_radius, SELECT_PADDING_PX,
};
use crate::model::elements::PathPoints;
use crate::model::interaction::{layout_bounds, visual_bounds};
use crate::model::{Element, ElementId, Point, Rect};
use leptos::*;

/// Compute the padded bounding box for selection handles.
/// Uses frozen bounds during a rotation drag, otherwise recomputes from current elements.
#[inline]
pub(super) fn compute_padded_bounds(
    ids: &[ElementId],
    els: &[Element],
    frozen: Option<Rect>,
    wpx: f64,
) -> Rect {
    let mut b = if let Some(fb) = frozen {
        fb
    } else {
        selection_bounds(ids, els).unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0))
    };
    b = b.padded(selection_padding(ids, els, wpx));
    b
}

/// Centre the handle assembly rotates about. While a rotation drag freezes the
/// frame, the pivot stays where the drag started; otherwise a single selection
/// spins around its element's layout centre, the point the element itself
/// rotates around. (A Text's tight glyph box is not centred on that layout
/// box, so using the drawn box centre would swing the handles off the glyphs.)
#[inline]
pub(super) fn selection_pivot(
    ids: &[ElementId],
    els: &[Element],
    b: Rect,
    frozen: Option<Rect>,
) -> Point {
    if let Some(fb) = frozen {
        return fb.center();
    }
    if ids.len() == 1 {
        if let Some(el) = els.iter().find(|el| el.id() == ids[0]) {
            return layout_bounds(el).center();
        }
    }
    b.center()
}

/// Determine the rotation angle to apply to the selection handle assembly.
/// Single-select uses the element's own rotation (plus drag delta during rotate);
/// multi-select only uses the drag delta.
#[inline]
pub(super) fn compute_rotation(
    ids: &[ElementId],
    els: &[Element],
    rotation_delta: RwSignal<f64>,
) -> f64 {
    if ids.len() == 1 {
        let el_rot = els
            .iter()
            .find(|el| el.id() == ids[0])
            .map(|el| el.data().rotation)
            .unwrap_or(0.0);
        let delta = rotation_delta.get();
        if el_rot == 0.0 && delta != 0.0 {
            delta
        } else {
            el_rot
        }
    } else {
        rotation_delta.get()
    }
}

/// Render one dashed per-element wireframe box for multi-select mode.
#[inline]
pub(super) fn render_individual_box(
    b: Rect,
    pad: f64,
    rot: f64,
    pivot: Option<Point>,
    hex: &'static str,
) -> View {
    let rect = view! {
        <rect
            x=b.x - pad
            y=b.y - pad
            width=b.w + pad * 2.0
            height=b.h + pad * 2.0
            fill="none"
            stroke=hex
            stroke-width="0.5"
            stroke-dasharray="3 2"
            vector-effect="non-scaling-stroke"
            pointer-events="none"
        />
    };
    if let Some(pivot) = pivot.filter(|_| rot != 0.0) {
        let deg = rot.to_degrees();
        view! {
            <g transform=format!("rotate({} {} {})", deg, pivot.x, pivot.y)>
                {rect}
            </g>
        }
        .into_view()
    } else {
        rect.into_view()
    }
}

/// Thin dashed per-element rectangles for multi-select mode.
/// Excludes path-based elements (Line, Arrow, Freehand).
/// Each box is individually rotated to match its element's orientation.
#[inline]
pub(super) fn render_multi_select_boxes(
    ids: &[ElementId],
    els: &[Element],
    hex: &'static str,
    wpx: f64,
) -> Vec<View> {
    if ids.len() <= 1 {
        return vec![];
    }
    els.iter()
        .filter(|el| ids.contains(&el.id()) && el.path_points().is_none())
        .map(|el| {
            let b = visual_bounds(el);
            let pad = SELECT_PADDING_PX * wpx + stroke_radius(el);
            let rot = el.data().rotation;
            let pivot = (rot != 0.0).then(|| layout_bounds(el).center());
            render_individual_box(b, pad, rot, pivot, hex)
        })
        .collect()
}

/// Solid bounding-box rectangle with 8 hollow resize handle circles. The
/// box is drawn as 8 segments that stop short of every circle, so the lines
/// never cross through a handle.
#[inline]
pub(super) fn render_bbox_overlay(
    bx: f64,
    by: f64,
    bw: f64,
    bh: f64,
    hr: f64,
    hex: &'static str,
    wpx: f64,
) -> View {
    let corners = [
        (bx, by),
        (bx + bw / 2.0, by),
        (bx + bw, by),
        (bx, by + bh / 2.0),
        (bx + bw, by + bh / 2.0),
        (bx, by + bh),
        (bx + bw / 2.0, by + bh),
        (bx + bw, by + bh),
    ];

    let clear = hr + 2.0 * wpx;
    let xs = [bx, bx + bw / 2.0, bx + bw];
    let ys = [by, by + bh / 2.0, by + bh];

    let mut segments: Vec<(f64, f64, f64, f64)> = Vec::new();
    for y in [by, by + bh] {
        for (start, end) in [(xs[0], xs[1]), (xs[1], xs[2])] {
            if end - start > clear * 2.0 {
                segments.push((start + clear, y, end - clear, y));
            }
        }
    }
    for x in [bx, bx + bw] {
        for (start, end) in [(ys[0], ys[1]), (ys[1], ys[2])] {
            if end - start > clear * 2.0 {
                segments.push((x, start + clear, x, end - clear));
            }
        }
    }

    view! {
        {segments
            .iter()
            .map(|&(x1, y1, x2, y2)| {
                view! {
                    <line
                        x1=x1
                        y1=y1
                        x2=x2
                        y2=y2
                        stroke=hex
                        stroke-width="1"
                        vector-effect="non-scaling-stroke"
                        pointer-events="none"
                    />
                }
                .into_view()
            })
            .collect_view()}
        {corners
            .iter()
            .map(|&(hx, hy)| {
                view! {
                    <circle
                        cx=hx
                        cy=hy
                        r=hr
                        fill="none"
                        stroke=hex
                        stroke-width="1"
                        vector-effect="non-scaling-stroke"
                        pointer-events="none"
                    />
                }
                .into_view()
            })
            .collect_view()}
    }
    .into_view()
}

/// Four-way move crosshair SVG icon centred at `(cx, cy)`.
#[inline]
pub(super) fn render_move_icon(hex: &'static str, cx: f64, cy: f64, wpx: f64) -> View {
    view! {
        <g
            stroke=hex
            stroke-width="1.5"
            fill="none"
            transform=format!("translate({} {}) scale({}) translate(-12 -12)", cx, cy, 0.9375 * wpx)
            pointer-events="none"
        >
            <path d="M12 3 L12 21 M3 12 L21 12" />
            <path d="M9 6 L12 3 L15 6" />
            <path d="M9 18 L12 21 L15 18" />
            <path d="M6 9 L3 12 L6 15" />
            <path d="M18 9 L21 12 L18 15" />
        </g>
    }
    .into_view()
}

/// Move cross (centred on bbox) and rotation-arrow (above top edge) icons.
/// Not interactive — hit-testing is analytic in `handle_selection_handles`.
#[inline]
pub(super) fn render_move_rotate_icons(
    hex: &'static str,
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    wpx: f64,
) -> View {
    let move_icon = render_move_icon(hex, cx, cy, wpx);
    let rotate_icon = view! {
        <g
            stroke=hex
            stroke-width="1.5"
            fill="none"
            transform=format!("translate({} {}) scale({}) translate(-12 -12)", rx, ry, 0.75 * wpx)
            pointer-events="none"
        >
            <path d="M12 4 A8 8 0 1 1 4 12" />
            <path d="M1.8 11.6 L4 9 L6.2 11.6" />
        </g>
    };
    view! {
        {move_icon}
        {rotate_icon}
    }
    .into_view()
}

pub(super) fn render_chart_handles(
    ids: &[ElementId],
    els: &[Element],
    hex: &'static str,
    fill: &'static str,
    wpx: f64,
) -> Vec<View> {
    if ids.len() != 1 {
        return Vec::new();
    }
    let Some(Element::Chart(chart)) = els.first() else {
        return Vec::new();
    };
    let dot_r = 4.2 * wpx;
    let inner_r = 1.8 * wpx;
    chart
        .unrotated_value_handles()
        .into_iter()
        .map(|(_, p)| {
            view! {
                <g pointer-events="none">
                    <circle
                        cx=p.x
                        cy=p.y
                        r=dot_r
                        fill=fill
                        stroke=hex
                        stroke-width="1.75"
                        vector-effect="non-scaling-stroke"
                    />
                    <circle cx=p.x cy=p.y r=inner_r fill=hex />
                </g>
            }
            .into_view()
        })
        .collect()
}

pub(super) fn render_frame_focus_badge(
    ids: &[ElementId],
    els: &[Element],
    b: Rect,
    hex: &'static str,
    fill: &'static str,
    wpx: f64,
) -> Option<View> {
    if ids.len() != 1 {
        return None;
    }
    let Some(Element::Frame(_)) = els.first() else {
        return None;
    };
    let badge = frame_focus_badge_rect(b, wpx);
    let rx_pill = 4.0 * wpx;
    let fs = 10.5 * wpx;
    let icon_scale = 0.48 * wpx;
    let icon_cx = badge.x + 11.0 * wpx;
    let icon_cy = badge.y + badge.h / 2.0;
    let text_x = badge.x + 21.0 * wpx;
    let text_y = badge.y + badge.h * 0.70;
    Some(
        view! {
            <g pointer-events="none">
                <rect
                    x=badge.x
                    y=badge.y
                    width=badge.w
                    height=badge.h
                    rx=rx_pill
                    ry=rx_pill
                    fill=fill
                    stroke=hex
                    stroke-width="1.25"
                    vector-effect="non-scaling-stroke"
                />
                <g
                    stroke=hex
                    stroke-width="2"
                    fill="none"
                    transform=format!(
                        "translate({} {}) scale({}) translate(-12 -12)",
                        icon_cx, icon_cy, icon_scale
                    )
                >
                    <circle cx="12" cy="12" r="3" />
                    <path d="M3 7V5a2 2 0 0 1 2-2h2" />
                    <path d="M17 3h2a2 2 0 0 1 2 2v2" />
                    <path d="M21 17v2a2 2 0 0 1-2 2h-2" />
                    <path d="M7 21H5a2 2 0 0 1-2-2v-2" />
                </g>
                <text
                    x=text_x
                    y=text_y
                    font-size=fs
                    font-family=crate::model::elements::text::FONT_STACK
                    font-weight="600"
                    fill=hex
                    style="user-select: none;"
                >
                    "Focus"
                </text>
            </g>
        }
        .into_view(),
    )
}
