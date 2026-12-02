use crate::model::{
    ChartStyle, Color, ConnectorVariant, Element, ElementId, ElementStyle, FrameStyle, LineStyle,
    Scene, TextAlign,
};
use crate::ui::dock::Tool;
use crate::ui::styles;
use leptos::*;
use std::rc::Rc;

pub struct PanelSnapshot {
    pub style: ElementStyle,
    pub line_style: LineStyle,
    pub align: TextAlign,
    pub embedded_color: Color,
    pub connector_variant: ConnectorVariant,
    pub chart_style: ChartStyle,
    pub frame_style: FrameStyle,
}

/// Read all styling-panel fields from the first selected element in a single
/// zero-clone `with_element` lookup, falling back to draw-mode defaults.
#[allow(clippy::too_many_arguments)]
pub fn read_panel_snapshot(
    scene: &Scene,
    ids: &[ElementId],
    default_style: &ElementStyle,
    default_line_style: &LineStyle,
    default_connector_variant: ConnectorVariant,
    default_chart_style: &ChartStyle,
    default_frame_style: &FrameStyle,
    tool: Tool,
) -> PanelSnapshot {
    if let Some(&id) = ids.first() {
        if let Some(snap) = scene.with_element(id, |el, _| {
            let d = el.data();
            let line_style = match el {
                Element::Line(l) => l.line_style.clone(),
                Element::Connector(c) => c.line_style.clone(),
                _ => LineStyle::default(),
            };
            let align = match el {
                Element::Text(t) => t.align,
                _ => TextAlign::Left,
            };
            let embedded_color = d
                .embedded_text
                .as_ref()
                .map(|text| text.color)
                .unwrap_or_default();
            let connector_variant = match el {
                Element::Connector(c) => c.variant,
                _ => default_connector_variant,
            };
            let chart_style = match el {
                Element::Chart(chart) => chart.chart_style(),
                _ => default_chart_style.clone(),
            };
            let frame_style = match el {
                Element::Frame(frame) => FrameStyle {
                    preset: frame.preset,
                    orientation: frame.orientation,
                    opacity: frame.data.style.opacity,
                },
                _ => *default_frame_style,
            };
            PanelSnapshot {
                style: d.style.clone(),
                line_style,
                align,
                embedded_color,
                connector_variant,
                chart_style,
                frame_style,
            }
        }) {
            return snap;
        }
    }
    let mut style = default_style.clone();
    if tool == Tool::Frame {
        style.opacity = default_frame_style.opacity;
    }
    PanelSnapshot {
        style,
        line_style: default_line_style.clone(),
        align: TextAlign::Left,
        embedded_color: Color::default(),
        connector_variant: default_connector_variant,
        chart_style: default_chart_style.clone(),
        frame_style: *default_frame_style,
    }
}

pub fn set_if_changed<T: PartialEq + 'static>(sig: RwSignal<T>, value: T) {
    if sig.with_untracked(|cur| *cur != value) {
        sig.set(value);
    }
}

pub fn arrowhead_icon(on: bool, is_end: bool) -> impl IntoView {
    let (tx, ty, lx, ly, rx, ry) = if is_end {
        (20.0, 12.0, 13.0, 6.0, 13.0, 18.0)
    } else {
        (4.0, 12.0, 11.0, 6.0, 11.0, 18.0)
    };
    view! {
        <svg
            xmlns="http://www.w3.org/2000/svg"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            class="w-6 h-6"
        >
            <line x1="4" y1="12" x2="20" y2="12" />
            {if on {
                Some(
                    leptos::view! {
                        <polyline points=format!(
                            "{:.0},{:.0} {:.0},{:.0} {:.0},{:.0}",
                            lx,
                            ly,
                            tx,
                            ty,
                            rx,
                            ry,
                        ) />
                    }
                        .into_view(),
                )
            } else {
                None
            }}
        </svg>
    }
}

fn seg_control<T: PartialEq + Copy + 'static>(
    options: &'static [(T, &'static str)],
    active: Signal<T>,
    on_change: Rc<dyn Fn(T)>,
    content: Rc<dyn Fn(T, &'static str) -> View>,
) -> impl IntoView {
    let last = options.len() - 1;
    view! {
        <div class="flex rounded-md border border-border overflow-hidden">
            {options
                .iter()
                .enumerate()
                .map(|(i, (val, label))| {
                    let is_last = i == last;
                    let val = *val;
                    let label = *label;
                    let on_change = on_change.clone();
                    let content = content.clone();
                    view! {
                        <button
                            class=move || {
                                let base = if active.get() == val {
                                    styles::SEG_BTN_ACTIVE
                                } else {
                                    styles::SEG_BTN_INACTIVE
                                };
                                format!("{} flex flex-1 items-center justify-center", base)
                            }
                            class:border-r=move || !is_last
                            class:border-border=move || !is_last
                            title=label
                            aria-label=label
                            on:click=move |_| on_change(val)
                        >
                            {content(val, label)}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

pub fn uniform_icon_seg<T: PartialEq + Copy + 'static>(
    options: &'static [(T, &'static str)],
    active: Signal<T>,
    on_change: Rc<dyn Fn(T)>,
    icon: fn(T) -> View,
) -> impl IntoView {
    seg_control(options, active, on_change, Rc::new(move |val, _| icon(val)))
}

pub fn swatch_row(
    color_swatches: &'static [&'static str],
    is_active: Rc<dyn Fn(&Color) -> bool>,
    on_click: Rc<dyn Fn(Color)>,
) -> Vec<impl IntoView> {
    color_swatches
        .iter()
        .map(|&hex| {
            let on_click = on_click.clone();
            let is_active = is_active.clone();
            let c = Color::new(hex);
            let cc = c;
            view! {
                <button
                    class=move || {
                        if is_active(&cc) { styles::BTN_SWATCH_SEL } else { styles::BTN_SWATCH_OFF }
                    }
                    style:background-color=hex
                    on:click=move |_| on_click(c)
                />
            }
        })
        .collect()
}
