use super::super::utils::{HANDLE_RESIZE_RADIUS_PX, ROTATE_HANDLE_OFFSET_PX};
use super::bbox::render_move_icon;
use crate::model::elements::path::segment_midpoint;
use crate::model::elements::{Bounds, PathPoints};
use crate::model::Element;
use leptos::*;

/// Path-point dots, segment-midpoint (ghost) handles, and move cross icon
/// for a single-selected path element (Line, Arrow, Freehand).
/// Returns `None` if the element has no path points.
#[inline]
pub(super) fn render_path_element_overlay(
    el: &Element,
    hex: &'static str,
    fill: &'static str,
    wpx: f64,
) -> Option<View> {
    let points = el.path_points()?;
    let n = points.len();
    let b = el.bounds();
    let mx = b.x + b.w / 2.0;
    let my = b.y - ROTATE_HANDLE_OFFSET_PX * wpx;
    let dot_r = HANDLE_RESIZE_RADIUS_PX * wpx;

    let path_handles: Vec<_> = points
        .iter()
        .map(|p| {
            view! {
                <circle
                    cx=p.x
                    cy=p.y
                    r=dot_r
                    fill=fill
                    stroke=hex
                    stroke-width="1.5"
                    vector-effect="non-scaling-stroke"
                    pointer-events="none"
                />
            }
            .into_view()
        })
        .collect();

    let cm = el.curve_mode();
    let ghost_r = 3.5 * wpx;
    let ghost_handles: Vec<View> = if el.editable_midpoints() {
        (0..n.saturating_sub(1))
            .filter_map(|i| {
                let (gx, gy) = segment_midpoint(points, cm, i)?;
                Some(
                    view! {
                        <circle
                            cx=gx
                            cy=gy
                            r=ghost_r
                            fill="none"
                            stroke=hex
                            stroke-width="1"
                            vector-effect="non-scaling-stroke"
                            pointer-events="none"
                        />
                    }
                    .into_view(),
                )
            })
            .collect()
    } else {
        Vec::new()
    };

    let move_icon = render_move_icon(hex, mx, my, wpx);

    // Connectors route themselves, so their adjustable handles depend on the
    // variant: one bow point for curves, a dot on every elbow section, and
    // nothing extra for direct lines.
    let route_r = 4.0 * wpx;
    let route_handles: Vec<View> = match el {
        Element::Connector(connector) => connector
            .route_handles()
            .into_iter()
            .map(|(_, p)| {
                view! {
                    <circle
                        cx=p.x
                        cy=p.y
                        r=route_r
                        fill=hex
                        stroke=hex
                        stroke-width="1"
                        vector-effect="non-scaling-stroke"
                        pointer-events="none"
                    />
                }
                .into_view()
            })
            .collect(),
        _ => Vec::new(),
    };

    Some(
        view! {
            {path_handles}
            {ghost_handles}
            {route_handles}
            {move_icon}
        }
        .into_view(),
    )
}
