use crate::canvas::settings::{CanvasSettings, CenterStyle, GridStyle};
use crate::canvas::viewport::Viewport;
use leptos::*;

/// Returns a reactive closure that renders the grid pattern and centre indicator.
pub fn grid_overlay(
    settings: RwSignal<CanvasSettings>,
    hide_center: RwSignal<bool>,
    viewport: RwSignal<Viewport>,
) -> impl Fn() -> View {
    // Memoize world_per_px so pure viewport pans do not rebuild the grid SVG DOM.
    let wpx = create_memo(move |_| viewport.with(|vp| vp.world_per_px()));
    // Memoize only grid/center/theme fields so unrelated settings edits do not rebuild the grid SVG.
    let grid_cfg = create_memo(move |_| {
        settings.with(|s| (s.grid_style, s.grid_size, s.center_style, s.theme))
    });
    move || {
        let (gs, grid_size, center_style, theme) = grid_cfg.get();
        let sz = grid_size.px();
        let half = sz / 2.0;
        let grid_color = theme.grid();

        let pattern = match gs {
            GridStyle::Dot => view! {
                <pattern
                    id="grid-dot"
                    width=sz.to_string()
                    height=sz.to_string()
                    patternUnits="userSpaceOnUse"
                    patternTransform=format!("translate({}, {})", -half, -half)
                >
                    <circle
                        cx=half.to_string()
                        cy=half.to_string()
                        r="1.5"
                        fill=grid_color
                        fill-opacity="0.25"
                    />
                </pattern>
            }
            .into_view(),
            GridStyle::Line => view! {
                <pattern
                    id="grid-line"
                    width=sz.to_string()
                    height=sz.to_string()
                    patternUnits="userSpaceOnUse"
                >
                    <path
                        d=format!("M {} 0 L 0 0 0 {}", sz, sz)
                        fill="none"
                        stroke=grid_color
                        stroke-opacity="0.25"
                        stroke-width="1"
                        shape-rendering="crispEdges"
                    />
                </pattern>
            }
            .into_view(),
            GridStyle::Off => view! {}.into_view(),
        };

        let rect = match gs {
            GridStyle::Off => view! {}.into_view(),
            _ => {
                let fill_id = match gs {
                    GridStyle::Dot => "url(#grid-dot)",
                    GridStyle::Line => "url(#grid-line)",
                    _ => "",
                };
                view! { <rect x="-100000" y="-100000" width="200000" height="200000" fill=fill_id /> }
                .into_view()
            }
        };

        // The centre marker is hidden with a class rather than removed: a
        // pointerdown that hides the welcome overlay must not replace DOM
        // nodes, or Leptos's delegated handler loses the event target and the
        // canvas never sees the click.
        let hidden = move || hide_center.get();
        // The marker lives in world coordinates, so undo the viewport zoom to
        // keep its arms and dot the same size on screen at every zoom level.
        let center_scale = move || format!("scale({})", wpx.get());
        let center = match center_style {
            CenterStyle::Crosshair => view! {
                <g class:hidden=hidden transform=center_scale>
                    <path d="M-12,0 L12,0 M0,-12 L0,12" stroke=theme.accent() stroke-width="2" />
                </g>
            }
            .into_view(),
            CenterStyle::Dot => view! {
                <g class:hidden=hidden transform=center_scale>
                    <circle cx="0" cy="0" r="3" fill=theme.accent() />
                </g>
            }
            .into_view(),
            CenterStyle::Off => view! {}.into_view(),
        };

        view! {
            <defs>{pattern}</defs>
            {rect}
            {center}
        }
        .into_view()
    }
}
