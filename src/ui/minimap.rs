use crate::canvas::settings::CanvasSettings;
use crate::canvas::Viewport;
use crate::model::{Bounds, Element, Point, Rect, Scene};
use crate::ui::styles;
use leptos::{ev, *};

const MAP_W: f64 = 176.0;
const MAP_H: f64 = 112.0;
const MAP_PAD: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct MinimapProjection {
    world: Rect,
    scale: f64,
    origin_x: f64,
    origin_y: f64,
}

impl MinimapProjection {
    fn from_bounds(content: Rect, viewport_rect: Rect) -> Self {
        let union = content.union(&viewport_rect);
        let pad_x = (union.w * 0.12).max(80.0);
        let pad_y = (union.h * 0.12).max(80.0);
        let world = Rect::new(
            union.x - pad_x,
            union.y - pad_y,
            (union.w + pad_x * 2.0).max(1.0),
            (union.h + pad_y * 2.0).max(1.0),
        );
        let inner_w = MAP_W - MAP_PAD * 2.0;
        let inner_h = MAP_H - MAP_PAD * 2.0;
        let scale = (inner_w / world.w).min(inner_h / world.h);
        let origin_x = MAP_PAD + (inner_w - world.w * scale) * 0.5;
        let origin_y = MAP_PAD + (inner_h - world.h * scale) * 0.5;
        Self {
            world,
            scale,
            origin_x,
            origin_y,
        }
    }

    fn world_to_map(&self, p: Point) -> Point {
        Point::new(
            self.origin_x + (p.x - self.world.x) * self.scale,
            self.origin_y + (p.y - self.world.y) * self.scale,
        )
    }

    fn rect_to_map(&self, r: Rect) -> Rect {
        let tl = self.world_to_map(Point::new(r.x, r.y));
        Rect::new(
            tl.x,
            tl.y,
            (r.w * self.scale).max(2.0),
            (r.h * self.scale).max(2.0),
        )
    }

    fn map_to_world(&self, map_x: f64, map_y: f64) -> Point {
        Point::new(
            self.world.x + (map_x - self.origin_x) / self.scale,
            self.world.y + (map_y - self.origin_y) / self.scale,
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum MiniShapeKind {
    Frame,
    Ellipse,
    Box,
}

#[derive(Clone, Copy, PartialEq)]
struct MiniItem {
    rect: Rect,
    kind: MiniShapeKind,
}

#[component]
pub fn Minimap(
    scene: RwSignal<Scene>,
    viewport: RwSignal<Viewport>,
    settings: RwSignal<CanvasSettings>,
    screen_size: RwSignal<Point>,
) -> impl IntoView {
    let dragging = create_rw_signal(false);
    let svg_ref = create_node_ref::<leptos::svg::Svg>();

    let visible =
        create_memo(move |_| settings.with(|s| s.show_minimap) && scene.with(|sc| !sc.is_empty()));

    let items_and_bounds = create_memo(move |_| {
        scene.with(|sc| {
            let Some(content) = sc.content_bounds() else {
                return (None, Vec::new());
            };
            let mut items = Vec::with_capacity(sc.element_count());
            sc.for_each_element(|el| {
                let kind = match el {
                    Element::Frame(_) => MiniShapeKind::Frame,
                    Element::Ellipse(_) => MiniShapeKind::Ellipse,
                    _ => MiniShapeKind::Box,
                };
                items.push(MiniItem {
                    rect: el.bounds(),
                    kind,
                });
            });
            (Some(content), items)
        })
    });

    let projection = create_memo(move |_| {
        let (content, _) = items_and_bounds.get();
        let content = content?;
        let vp_rect = viewport.get().visible_rect(screen_size.get());
        Some(MinimapProjection::from_bounds(content, vp_rect))
    });

    let pan_to_client = move |client_x: f64, client_y: f64| {
        let Some(proj) = projection.get_untracked() else {
            return;
        };
        let Some(svg) = svg_ref.get_untracked() else {
            return;
        };
        let dom_rect = svg.get_bounding_client_rect();
        if dom_rect.width() <= 0.0 || dom_rect.height() <= 0.0 {
            return;
        }
        let mx = (client_x - dom_rect.left()) * (MAP_W / dom_rect.width());
        let my = (client_y - dom_rect.top()) * (MAP_H / dom_rect.height());
        let target = proj.map_to_world(mx, my);
        viewport.update(|vp| {
            vp.offset_x = target.x;
            vp.offset_y = target.y;
        });
    };

    let on_pointerdown = move |ev: ev::PointerEvent| {
        if ev.button() != 0 {
            return;
        }
        ev.stop_propagation();
        if let Some(svg) = svg_ref.get_untracked() {
            let _ = svg.set_pointer_capture(ev.pointer_id());
        }
        dragging.set(true);
        pan_to_client(ev.client_x() as f64, ev.client_y() as f64);
    };

    let on_pointermove = move |ev: ev::PointerEvent| {
        if !dragging.get_untracked() {
            return;
        }
        ev.stop_propagation();
        pan_to_client(ev.client_x() as f64, ev.client_y() as f64);
    };

    let on_pointerup = move |ev: ev::PointerEvent| {
        if !dragging.get_untracked() {
            return;
        }
        ev.stop_propagation();
        dragging.set(false);
        if let Some(svg) = svg_ref.get_untracked() {
            let _ = svg.release_pointer_capture(ev.pointer_id());
        }
    };

    view! {
        <Show when=move || visible.get()>
            <div
                class=format!(
                    "{} overflow-hidden p-1 cursor-crosshair select-none",
                    styles::PANEL
                )
                title="Minimap — click or drag to navigate"
            >
                <svg
                    node_ref=svg_ref
                    width=MAP_W
                    height=MAP_H
                    viewBox=format!("0 0 {MAP_W} {MAP_H}")
                    class="block rounded bg-bg/85"
                    on:pointerdown=on_pointerdown
                    on:pointermove=on_pointermove
                    on:pointerup=on_pointerup
                    on:pointercancel=move |_| dragging.set(false)
                >
                    {move || {
                        let Some(proj) = projection.get() else {
                            return view! {}.into_view();
                        };
                        let palette = settings.with(|s| s.theme.palette());
                        let (_, items) = items_and_bounds.get();
                        let vp_rect = proj.rect_to_map(viewport.get().visible_rect(screen_size.get()));

                        let shapes = items
                            .into_iter()
                            .map(|item| {
                                let r = proj.rect_to_map(item.rect);
                                match item.kind {
                                    MiniShapeKind::Frame => view! {
                                        <rect
                                            x=r.x
                                            y=r.y
                                            width=r.w
                                            height=r.h
                                            rx="1.5"
                                            fill="none"
                                            stroke=palette.fg
                                            stroke-opacity="0.45"
                                            stroke-width="1"
                                            stroke-dasharray="2 2"
                                        />
                                    }
                                    .into_view(),
                                    MiniShapeKind::Ellipse => view! {
                                        <ellipse
                                            cx=r.x + r.w * 0.5
                                            cy=r.y + r.h * 0.5
                                            rx=r.w * 0.5
                                            ry=r.h * 0.5
                                            fill=palette.fg
                                            fill-opacity="0.45"
                                        />
                                    }
                                    .into_view(),
                                    MiniShapeKind::Box => view! {
                                        <rect
                                            x=r.x
                                            y=r.y
                                            width=r.w
                                            height=r.h
                                            rx="1"
                                            fill=palette.fg
                                            fill-opacity="0.45"
                                        />
                                    }
                                    .into_view(),
                                }
                            })
                            .collect_view();

                        view! {
                            <g pointer-events="none">
                                {shapes}
                                <rect
                                    x=vp_rect.x
                                    y=vp_rect.y
                                    width=vp_rect.w
                                    height=vp_rect.h
                                    rx="2"
                                    fill=palette.accent
                                    fill-opacity="0.14"
                                    stroke=palette.accent
                                    stroke-width="1.25"
                                />
                            </g>
                        }
                        .into_view()
                    }}
                </svg>
            </div>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimap_projection_round_trips_world_coordinates_within_bounds() {
        let content = Rect::new(-200.0, -100.0, 600.0, 400.0);
        let vp = Rect::new(0.0, 0.0, 300.0, 200.0);
        let proj = MinimapProjection::from_bounds(content, vp);

        let world_pt = Point::new(125.0, 75.0);
        let mapped = proj.world_to_map(world_pt);
        assert!(mapped.x >= MAP_PAD && mapped.x <= MAP_W - MAP_PAD);
        assert!(mapped.y >= MAP_PAD && mapped.y <= MAP_H - MAP_PAD);

        let round_trip = proj.map_to_world(mapped.x, mapped.y);
        assert!((round_trip.x - world_pt.x).abs() < 1e-6);
        assert!((round_trip.y - world_pt.y).abs() < 1e-6);
    }
}
