mod alignment;
mod arrow;
mod chart;
mod color;
mod connector;
mod edit;
mod fill;
mod float_picker;
mod frame;
mod group;
mod layers;
mod sliders;
mod style;
mod utils;

use self::alignment::alignment_section;
use self::arrow::arrow_section;
use self::chart::chart_section;
use self::color::{color_section, embedded_text_color_section, ColorSlot};
use self::connector::{connector_section, ConnectorLabelAnchor};
use self::edit::edit_section;
use self::fill::fill_section;
use self::float_picker::float_picker;
use self::frame::frame_section;
use self::group::group_section;
use self::layers::layers_section;
use self::sliders::sliders_section;
use self::style::style_section;
use self::utils::{read_panel_snapshot, set_if_changed, uniform_icon_seg};
use crate::canvas::settings::CanvasSettings;
use crate::canvas::{CanvasMode, Viewport};
use crate::edit_ops;
use crate::edit_ops::{Clipboard, CopiedStyle};
use crate::model::{
    Bounds, ChartKind, ChartPalette, ChartStyle, Color, Connector, ConnectorVariant, CurveMode,
    EdgeStyle, Element, ElementId, ElementStyle, FrameOrientation, FramePreset, FrameStyle,
    LineStyle, Point, Scene, StrokeStyle, StylingKind, TextAlign,
};
use crate::ui::dock::Tool;
use crate::ui::{icon, styles};
use crate::util::window_size;
use leptos::*;
use leptos_color::Color as LpcColor;
use std::rc::Rc;
use wasm_bindgen::JsCast;

const ALIGN_OPTS: &[(TextAlign, &str)] = &[
    (TextAlign::Left, "Align left"),
    (TextAlign::Center, "Align center"),
    (TextAlign::Right, "Align right"),
];

fn text_align_icon(align: TextAlign) -> View {
    match align {
        TextAlign::Left => icon::text_align_left().into_view(),
        TextAlign::Center => icon::text_align_center().into_view(),
        TextAlign::Right => icon::text_align_right().into_view(),
    }
}

/// Style mutation applied to the selected elements, or to the default style
/// when the selection is empty.
type UpdateStyle = Rc<dyn Fn(&dyn Fn(&mut ElementStyle))>;

/// The same for freehand line styles.
type UpdateLineStyle = Rc<dyn Fn(&dyn Fn(&mut LineStyle))>;

/// The same for chart styles.
type UpdateChartStyle = Rc<dyn Fn(&dyn Fn(&mut ChartStyle))>;

/// The same for frame styles.
type UpdateFrameStyle = Rc<dyn Fn(&dyn Fn(&mut FrameStyle))>;

#[derive(Clone)]
pub struct StylingPanelContext {
    pub scene: RwSignal<Scene>,
    pub selected_ids: RwSignal<Vec<ElementId>>,
    pub selected_tool: RwSignal<Tool>,
    pub defaults: crate::canvas::DefaultStyles,
    pub chart_editing_id: RwSignal<Option<ElementId>>,
    pub viewport: RwSignal<Viewport>,
    pub clipboard: RwSignal<Clipboard>,
    pub style_clipboard: RwSignal<Option<CopiedStyle>>,
    pub push_snapshot: Rc<dyn Fn()>,
    pub canvas_mode: RwSignal<CanvasMode>,
    pub cursor_world: RwSignal<Point>,
    pub settings: RwSignal<CanvasSettings>,
    pub on_save_snippet: Rc<dyn Fn()>,
    pub notifications: crate::ui::notify::Notifications,
    pub zone: Signal<crate::ui::panel_zone::PanelZone>,
}

fn mutate_selected_elements(
    scene: RwSignal<Scene>,
    ids: &[ElementId],
    push_snapshot: &Rc<dyn Fn()>,
    update: impl Fn(&mut Element),
) {
    edit_ops::mutate_scene(scene, push_snapshot, |scene| {
        for id in ids {
            if let Some(mut element) = scene.element_by_id_mut(*id) {
                update(&mut element);
            }
        }
    });
}

#[component]
pub fn StylingPanel(context: StylingPanelContext) -> impl IntoView {
    let StylingPanelContext {
        scene,
        selected_ids,
        selected_tool,
        defaults,
        chart_editing_id,
        viewport,
        clipboard,
        style_clipboard,
        push_snapshot,
        canvas_mode,
        cursor_world,
        settings,
        on_save_snippet,
        notifications,
        zone,
    } = context;
    let is_horizontal = Signal::derive(move || zone.get().is_horizontal());
    let styling_kind = Signal::derive(move || {
        let ids = selected_ids.get();
        let kind = leptos::untrack(|| {
            ids.first().and_then(|&id| {
                scene.with_untracked(|scene| scene.with_element(id, |el, _| el.styling_kind()))
            })
        });
        kind.unwrap_or_else(|| selected_tool.get().styling_kind())
    });

    let is_text = Signal::derive(move || styling_kind.get() == StylingKind::Text);
    let is_line_or_arrow = Signal::derive(move || {
        matches!(styling_kind.get(), StylingKind::Line | StylingKind::Arrow)
    });
    let is_connector = Signal::derive(move || styling_kind.get() == StylingKind::Connector);
    let is_arrow = Signal::derive(move || {
        matches!(
            styling_kind.get(),
            StylingKind::Arrow | StylingKind::Connector
        )
    });
    let is_chart = Signal::derive(move || styling_kind.get() == StylingKind::Chart);
    let is_frame = Signal::derive(move || styling_kind.get() == StylingKind::Frame);
    let is_rect = Signal::derive(move || {
        matches!(
            styling_kind.get(),
            StylingKind::Rectangle | StylingKind::Chart
        )
    });
    let is_freehand = Signal::derive(move || styling_kind.get() == StylingKind::Freehand);
    let is_image = Signal::derive(move || styling_kind.get() == StylingKind::Image);
    // Images keep only the opacity slider; stroke and fill do nothing to them.
    let hide_stroke = Signal::derive(move || is_text.get() || is_image.get());
    let base_kind = Signal::derive(move || {
        !is_text.get()
            && !is_line_or_arrow.get()
            && !is_connector.get()
            && !is_freehand.get()
            && !is_image.get()
    });
    let has_single_selected_chart = Signal::derive(move || {
        let ids = selected_ids.get();
        ids.len() == 1
            && scene.with(|s| {
                s.with_element(ids[0], |el, _| matches!(el, Element::Chart(_)))
                    .unwrap_or(false)
            })
    });
    let has_single_selected_frame = Signal::derive(move || {
        let ids = selected_ids.get();
        ids.len() == 1
            && scene.with(|s| {
                s.with_element(ids[0], |el, _| matches!(el, Element::Frame(_)))
                    .unwrap_or(false)
            })
    });

    let init = scene.with_untracked(|scene| {
        read_panel_snapshot(
            scene,
            &selected_ids.get_untracked(),
            defaults,
            selected_tool.get_untracked(),
        )
    });

    let local_style = create_rw_signal(init.style);
    let local_line_style = create_rw_signal(init.line_style);
    let local_embedded_text_color = create_rw_signal(init.embedded_color);
    let has_embedded_text = Signal::derive(move || {
        let ids = selected_ids.get();
        if ids.len() != 1 {
            return false;
        }
        scene.with(|scene| {
            scene
                .with_element(ids[0], |el, _| el.data().embedded_text.is_some())
                .unwrap_or(false)
        })
    });
    let local_connector_variant = create_rw_signal(init.connector_variant);
    let local_connector_label_anchor = create_rw_signal(ConnectorLabelAnchor::Mid);
    let local_connector_label_size = create_rw_signal(local_style.get_untracked().font_size);
    let has_connector_label = Signal::derive(move || {
        let ids = selected_ids.get();
        if ids.is_empty() {
            return false;
        }
        scene.with(|scene| {
            ids.iter().any(|&id| {
                scene
                    .with_element(id, |el, _| {
                        matches!(el, Element::Connector(c) if c.data.embedded_text.as_ref().is_some_and(|l| !l.wrapped.raw.is_empty()))
                    })
                    .unwrap_or(false)
            })
        })
    });
    let local_chart_style = create_rw_signal(init.chart_style);
    let local_frame_style = create_rw_signal(init.frame_style);
    let local_image_lock_aspect = create_rw_signal(true);
    let local_image_crop = create_rw_signal(crate::model::elements::image::ImageCrop::default());

    let stroke_size = create_rw_signal(local_style.get_untracked().stroke_width);
    let text_size = create_rw_signal(local_style.get_untracked().font_size);
    let text_align = create_rw_signal(init.align);
    let roundness = create_rw_signal(local_style.get_untracked().roundness);
    let opacity = create_rw_signal(local_style.get_untracked().opacity * 100.0);
    let is_rounded = Signal::derive(move || local_style.get().edge_style == EdgeStyle::Rounded);

    let active_slot = create_rw_signal(None::<ColorSlot>);
    let picker_ref: NodeRef<html::Div> = create_node_ref();

    create_effect(move |_| {
        if active_slot.get().is_some() {
            let handle =
                window_event_listener(leptos::ev::click, move |ev: web_sys::MouseEvent| {
                    if let Some(el) = picker_ref.get() {
                        if let Some(target) = ev.target() {
                            let target: web_sys::Node = target.unchecked_into();
                            if !el.contains(Some(&target)) {
                                active_slot.set(None);
                            }
                        }
                    }
                });
            on_cleanup(move || handle.remove());
        }
    });

    create_effect(move |_| {
        selected_ids.with(|_| ());
        selected_tool.with(|_| ());
        // Track scene and default style changes without cloning (this effect
        // re-runs on every drag step).
        scene.with(|_| ());
        defaults.track();
        let snap = leptos::untrack(|| {
            scene.with_untracked(|scene| {
                read_panel_snapshot(
                    scene,
                    &selected_ids.get_untracked(),
                    defaults,
                    selected_tool.get_untracked(),
                )
            })
        });
        set_if_changed(stroke_size, snap.style.stroke_width);
        set_if_changed(text_size, snap.style.font_size);
        set_if_changed(text_align, snap.align);
        set_if_changed(roundness, snap.style.roundness);
        set_if_changed(opacity, snap.style.opacity * 100.0);
        set_if_changed(local_style, snap.style);
        set_if_changed(local_line_style, snap.line_style);
        set_if_changed(local_embedded_text_color, snap.embedded_color);
        set_if_changed(local_connector_variant, snap.connector_variant);
        let (anchor, conn_label_size) = selected_ids.with(|ids| {
            ids.first()
                .and_then(|&id| {
                    scene.with(|s| {
                        s.with_element(id, |el, _| match el {
                            Element::Connector(c) => Some((
                                ConnectorLabelAnchor::from_position(c.label_position),
                                c.data
                                    .embedded_text
                                    .as_ref()
                                    .map(|l| l.font_size)
                                    .unwrap_or(c.data.style.font_size),
                            )),
                            _ => None,
                        })
                        .flatten()
                    })
                })
                .unwrap_or((
                    ConnectorLabelAnchor::Mid,
                    local_style.get_untracked().font_size,
                ))
        });
        set_if_changed(local_connector_label_anchor, anchor);
        set_if_changed(local_connector_label_size, conn_label_size);
        set_if_changed(local_chart_style, snap.chart_style);
        set_if_changed(local_frame_style, snap.frame_style);
        let (img_lock, img_crop) = selected_ids.with(|ids| {
            ids.first()
                .and_then(|&id| {
                    scene.with(|s| {
                        s.with_element(id, |el, _| match el {
                            Element::Image(img) => {
                                Some((img.lock_aspect, img.crop.unwrap_or_default()))
                            }
                            _ => None,
                        })
                        .flatten()
                    })
                })
                .unwrap_or((true, crate::model::elements::image::ImageCrop::default()))
        });
        set_if_changed(local_image_lock_aspect, img_lock);
        set_if_changed(local_image_crop, img_crop);
    });

    let update_style: UpdateStyle = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move |f: &dyn Fn(&mut ElementStyle)| {
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                mutate_selected_elements(scene, &ids, &push_snapshot, |element| {
                    f(&mut element.data_mut().style);
                });
            } else {
                defaults.element.update(|s| f(s));
            }
        }
    });

    let update_line_style: UpdateLineStyle = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move |f: &dyn Fn(&mut LineStyle)| {
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                mutate_selected_elements(scene, &ids, &push_snapshot, |element| match element {
                    Element::Line(line) => f(&mut line.line_style),
                    Element::Connector(connector) => f(&mut connector.line_style),
                    _ => {}
                });
            } else {
                defaults.line.update(|ls| f(ls));
            }
        }
    });

    let set_color: Rc<dyn Fn(Color)> = Rc::new({
        let update_style = update_style.clone();
        move |c| {
            local_style.update(|s| s.stroke_color = c);
            update_style(&|s| s.stroke_color = c);
        }
    });

    let set_fill: Rc<dyn Fn(Option<Color>)> = Rc::new({
        let update_style = update_style.clone();
        move |c| {
            local_style.update(|s| s.fill_color = c);
            update_style(&|s| s.fill_color = c);
        }
    });

    let set_embedded_text_color: Rc<dyn Fn(Color)> = Rc::new({
        let local_color = local_embedded_text_color;
        let push_snapshot = push_snapshot.clone();
        move |color| {
            local_color.set(color);
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                mutate_selected_elements(scene, &ids, &push_snapshot, |element| {
                    if let Some(label) = &mut element.data_mut().embedded_text {
                        label.color = color;
                    }
                });
            }
        }
    });

    let picker_set_color = set_color.clone();
    let picker_set_fill = set_fill.clone();
    let picker_set_embedded_text_color = set_embedded_text_color.clone();

    let picker_color = Signal::derive(move || {
        let hex_str = match active_slot.get() {
            Some(ColorSlot::Stroke) => local_style.get().stroke_color.to_hex(),
            Some(ColorSlot::Fill) => local_style
                .get()
                .fill_color
                .as_ref()
                .map_or_else(|| Color::new(Color::WHITE).to_hex(), |c| c.to_hex()),
            Some(ColorSlot::EmbeddedText) => local_embedded_text_color.get().to_hex(),
            _ => String::new(),
        };
        LpcColor::from_html(&hex_str).unwrap_or_default()
    });

    let picker_on_change = Callback::new(move |lc: LpcColor| {
        let hex = lc.to_css_hex();
        let c = if hex.len() == 9 {
            Color::new(&hex[..7])
        } else {
            Color::new(&hex)
        };
        match active_slot.get_untracked() {
            Some(ColorSlot::Stroke) => picker_set_color(c),
            Some(ColorSlot::Fill) => picker_set_fill(Some(c)),
            Some(ColorSlot::EmbeddedText) => picker_set_embedded_text_color(c),
            None => {}
        }
    });

    let set_stroke_style: Rc<dyn Fn(StrokeStyle)> = Rc::new({
        let update_style = update_style.clone();
        move |v| {
            local_style.update(|s| s.stroke_style = v);
            update_style(&|s| s.stroke_style = v);
        }
    });

    let set_edge_style: Rc<dyn Fn(EdgeStyle)> = Rc::new({
        let update_style = update_style.clone();
        move |v| {
            local_style.update(|s| s.edge_style = v);
            update_style(&|s| s.edge_style = v);
        }
    });

    let set_curve_mode: Rc<dyn Fn(CurveMode)> = Rc::new({
        let update_line_style = update_line_style.clone();
        move |v| {
            local_line_style.update(|ls| ls.curve_mode = v);
            update_line_style(&|ls| ls.curve_mode = v);
        }
    });

    let set_connector_variant: Rc<dyn Fn(ConnectorVariant)> = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move |variant| {
            local_connector_variant.set(variant);
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                mutate_selected_elements(scene, &ids, &push_snapshot, |element| match element {
                    Element::Connector(connector) => connector.variant = variant,
                    // Older arrows are plain lines. Routing is meaningless for
                    // a line, so choosing a route promotes it to a connector.
                    Element::Line(line) => {
                        *element = Connector::from_line(line.clone(), variant, None, None).into();
                    }
                    _ => {}
                });
            } else {
                defaults.connector_variant.set(variant);
            }
        }
    });

    let set_connector_label_anchor: Rc<dyn Fn(ConnectorLabelAnchor)> = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move |anchor| {
            local_connector_label_anchor.set(anchor);
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                let pos = anchor.to_position();
                mutate_selected_elements(scene, &ids, &push_snapshot, |element| {
                    if let Element::Connector(connector) = element {
                        connector.label_position = pos;
                    }
                });
            }
        }
    });

    let set_connector_label_size: Rc<dyn Fn(f64)> = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move |val| {
            let clamped = val.max(crate::model::elements::text::MIN_FONT_SIZE);
            local_connector_label_size.set(clamped);
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                mutate_selected_elements(scene, &ids, &push_snapshot, |element| {
                    if let Element::Connector(connector) = element {
                        connector.data.style.font_size = clamped;
                        if let Some(label) = connector.data.embedded_text.as_mut() {
                            label.font_size = clamped;
                        }
                    }
                });
            }
        }
    });

    let set_start_arrowhead: Rc<dyn Fn()> = Rc::new({
        let update_line_style = update_line_style.clone();
        move || {
            let new = !local_line_style.get_untracked().has_start_arrowhead;
            local_line_style.update(|ls| ls.has_start_arrowhead = new);
            update_line_style(&|ls| ls.has_start_arrowhead = new);
        }
    });

    let set_end_arrowhead: Rc<dyn Fn()> = Rc::new({
        let update_line_style = update_line_style.clone();
        move || {
            let new = !local_line_style.get_untracked().has_end_arrowhead;
            local_line_style.update(|ls| ls.has_end_arrowhead = new);
            update_line_style(&|ls| ls.has_end_arrowhead = new);
        }
    });

    let stroke_size_cb: Rc<dyn Fn(f64)> = Rc::new({
        let update_style = update_style.clone();
        move |val| update_style(&|style| style.stroke_width = val)
    });

    let text_size_cb: Rc<dyn Fn(f64)> = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move |val| {
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                mutate_selected_elements(scene, &ids, &push_snapshot, |element| {
                    element.data_mut().style.font_size = val;
                    if let Element::Text(text) = element {
                        text.font_changed();
                    }
                });
            } else {
                defaults.element.update(|s| s.font_size = val);
            }
        }
    });

    let set_text_align: Rc<dyn Fn(TextAlign)> = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move |val| {
            let ids = selected_ids.get_untracked();
            if ids.is_empty() {
                return;
            }
            let changed = scene.with_untracked(|s| {
                ids.iter().any(|id| {
                    s.with_element(
                        *id,
                        |el, _| matches!(el, Element::Text(t) if t.align != val),
                    )
                    .unwrap_or(false)
                })
            });
            if !changed {
                return;
            }
            mutate_selected_elements(scene, &ids, &push_snapshot, |element| {
                if let Element::Text(text) = element {
                    text.set_alignment(val);
                }
            });
        }
    });

    let roundness_cb: Rc<dyn Fn(f64)> = Rc::new({
        let update_style = update_style.clone();
        move |val| {
            local_style.update(|s| s.roundness = val);
            update_style(&|s| s.roundness = val);
        }
    });

    let opacity_cb: Rc<dyn Fn(f64)> = Rc::new({
        let update_style = update_style.clone();
        move |val| {
            let v = (val / 100.0).clamp(0.0, 1.0);
            if selected_ids.get_untracked().is_empty()
                && selected_tool.get_untracked() == Tool::Frame
            {
                defaults.frame.update(|fs| fs.opacity = v);
            } else {
                update_style(&|style| style.opacity = v);
            }
        }
    });

    let update_chart_style: UpdateChartStyle = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move |f: &dyn Fn(&mut ChartStyle)| {
            local_chart_style.update(|cs| f(cs));
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                edit_ops::mutate_scene(scene, &push_snapshot, |scene| {
                    for id in &ids {
                        if let Some(mut element) = scene.element_by_id_mut(*id) {
                            if let Element::Chart(chart) = &mut *element {
                                let mut cs = chart.chart_style();
                                f(&mut cs);
                                chart.apply_chart_style(&cs);
                            }
                        }
                    }
                });
            } else {
                defaults.chart.update(|cs| f(cs));
            }
        }
    });

    let set_chart_kind: Rc<dyn Fn(ChartKind)> = Rc::new({
        let update_chart_style = update_chart_style.clone();
        move |kind| update_chart_style(&|cs| cs.kind = kind)
    });

    let set_chart_palette: Rc<dyn Fn(ChartPalette)> = Rc::new({
        let update_chart_style = update_chart_style.clone();
        move |pal| update_chart_style(&|cs| cs.palette = pal)
    });

    let toggle_chart_grid: Rc<dyn Fn()> = Rc::new({
        let update_chart_style = update_chart_style.clone();
        move || update_chart_style(&|cs| cs.show_grid = !cs.show_grid)
    });

    let toggle_chart_labels: Rc<dyn Fn()> = Rc::new({
        let update_chart_style = update_chart_style.clone();
        move || update_chart_style(&|cs| cs.show_labels = !cs.show_labels)
    });

    let toggle_chart_values: Rc<dyn Fn()> = Rc::new({
        let update_chart_style = update_chart_style.clone();
        move || update_chart_style(&|cs| cs.show_values = !cs.show_values)
    });

    let toggle_chart_legend: Rc<dyn Fn()> = Rc::new({
        let update_chart_style = update_chart_style.clone();
        move || update_chart_style(&|cs| cs.show_legend = !cs.show_legend)
    });

    let on_edit_chart_data: Rc<dyn Fn()> = Rc::new(move || {
        let ids = selected_ids.get_untracked();
        if ids.len() == 1 {
            let target = ids[0];
            if chart_editing_id.get_untracked() == Some(target) {
                chart_editing_id.set(None);
            } else {
                chart_editing_id.set(Some(target));
            }
        }
    });

    let update_frame_style: UpdateFrameStyle = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move |f: &dyn Fn(&mut FrameStyle)| {
            local_frame_style.update(|fs| f(fs));
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                edit_ops::mutate_scene(scene, &push_snapshot, |scene| {
                    for id in &ids {
                        if let Some(mut element) = scene.element_by_id_mut(*id) {
                            if let Element::Frame(frame) = &mut *element {
                                let mut fs = FrameStyle {
                                    preset: frame.preset,
                                    orientation: frame.orientation,
                                    opacity: frame.data.style.opacity,
                                };
                                f(&mut fs);
                                frame.apply_frame_style(&fs);
                            }
                        }
                    }
                });
            } else {
                defaults.frame.update(|fs| f(fs));
            }
        }
    });

    let set_frame_preset: Rc<dyn Fn(FramePreset)> = Rc::new({
        let update_frame_style = update_frame_style.clone();
        move |preset| update_frame_style(&|fs| fs.preset = preset)
    });

    let set_frame_orientation: Rc<dyn Fn(FrameOrientation)> = Rc::new({
        let update_frame_style = update_frame_style.clone();
        move |orient| update_frame_style(&|fs| fs.orientation = orient)
    });

    let frame_dimensions_label = Signal::derive(move || {
        let ids = selected_ids.get();
        if ids.len() == 1 {
            if let Some(summary) = scene.with(|s| {
                s.with_element(ids[0], |el, _| match el {
                    Element::Frame(f) => Some(f.dimensions_summary()),
                    _ => None,
                })
                .flatten()
            }) {
                return summary;
            }
        }
        let fs = local_frame_style.get();
        if let Some((w_px, h_px)) = fs.preset.size_px(fs.orientation) {
            let w_cm = crate::model::elements::frame::px_to_cm(w_px);
            let h_cm = crate::model::elements::frame::px_to_cm(h_px);
            let w_in = crate::model::elements::frame::px_to_in(w_px);
            let h_in = crate::model::elements::frame::px_to_in(h_px);
            format!(
                "{:.1} × {:.1} cm  ({:.1} × {:.1} in · {:.0} × {:.0} px)",
                w_cm, h_cm, w_in, h_in, w_px, h_px
            )
        } else {
            "Drag on canvas to create a custom-sized frame".to_string()
        }
    });

    let on_focus_frame: Rc<dyn Fn()> = Rc::new(move || {
        let ids = selected_ids.get_untracked();
        if let Some(&id) = ids.first() {
            if let Some(bounds) = scene.with_untracked(|s| {
                s.with_element(id, |el, _| match el {
                    Element::Frame(f) => Some(f.bounds()),
                    _ => None,
                })
                .flatten()
            }) {
                let screen = window_size();
                viewport.update(|vp| vp.fit_rect(bounds, screen, 72.0, 0.1, 20.0));
            }
        }
    });

    let toggle_image_lock_aspect: Rc<dyn Fn()> = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move || {
            let next = !local_image_lock_aspect.get_untracked();
            local_image_lock_aspect.set(next);
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                mutate_selected_elements(scene, &ids, &push_snapshot, |el| {
                    if let Element::Image(img) = el {
                        img.lock_aspect = next;
                    }
                });
            }
        }
    });

    let set_image_crop: Rc<dyn Fn(crate::model::elements::image::ImageCrop)> = Rc::new({
        let push_snapshot = push_snapshot.clone();
        move |crop| {
            let sanitized = crop.sanitized();
            local_image_crop.set(sanitized);
            let ids = selected_ids.get_untracked();
            if !ids.is_empty() {
                mutate_selected_elements(scene, &ids, &push_snapshot, |el| {
                    if let Element::Image(img) = el {
                        img.crop = (!sanitized.is_empty()).then_some(sanitized);
                    }
                });
            }
        }
    });

    let color_swatches: &[&str] = &[
        Color::WHITE,
        Color::YELLOW,
        Color::GREEN,
        Color::BLUE,
        Color::RED,
    ];

    view! {
        <div class=move || {
            let base = if is_horizontal.get() {
                "flex flex-row items-center gap-3 select-none flex-nowrap"
            } else {
                "flex flex-col gap-4 select-none"
            };
            format!("{base} animate-section-in")
        }>
            {frame_section(
                is_frame,
                has_single_selected_frame,
                local_frame_style,
                frame_dimensions_label,
                set_frame_preset,
                set_frame_orientation,
                on_focus_frame,
                is_horizontal,
            )}
            {chart_section(
                is_chart,
                has_single_selected_chart,
                local_chart_style,
                set_chart_kind,
                set_chart_palette,
                toggle_chart_grid,
                toggle_chart_labels,
                toggle_chart_values,
                toggle_chart_legend,
                on_edit_chart_data,
                is_horizontal,
            )}
            {sliders_section(
                stroke_size,
                stroke_size_cb,
                opacity,
                opacity_cb,
                text_size,
                text_size_cb,
                styling_kind,
                is_horizontal,
            )}
            {image_section(
                is_image,
                local_image_lock_aspect,
                local_image_crop,
                toggle_image_lock_aspect,
                set_image_crop,
                is_horizontal,
            )} <div
                class=move || if is_horizontal.get() { "flex flex-col gap-1 shrink-0" } else { "flex flex-col gap-1.5 mt-1" }
                class:hidden=move || !is_text.get()
            >
                <div class=styles::SETTINGS_LABEL class:mb-1=move || true>
                    Alignment
                </div>
                {uniform_icon_seg(
                    ALIGN_OPTS,
                    Signal::derive(move || text_align.get()),
                    set_text_align,
                    text_align_icon,
                )}
            </div>
            {style_section(
                local_style,
                local_line_style,
                set_stroke_style,
                set_curve_mode,
                set_edge_style,
                roundness,
                roundness_cb,
                hide_stroke,
                is_frame,
                is_line_or_arrow,
                is_rect,
                is_rounded,
                is_horizontal,
            )} {connector_section(
                is_connector,
                local_connector_variant,
                set_connector_variant,
                has_connector_label,
                local_connector_label_anchor,
                set_connector_label_anchor,
                local_connector_label_size,
                set_connector_label_size,
            )}
            {color_section(local_style, set_color, active_slot, color_swatches, hide_stroke)}
            {embedded_text_color_section(
                local_embedded_text_color,
                set_embedded_text_color,
                active_slot,
                color_swatches,
                has_embedded_text,
            )} {fill_section(local_style, set_fill, active_slot, base_kind, color_swatches)}
            {arrow_section(is_arrow, local_line_style, set_start_arrowhead, set_end_arrowhead)}
            {edit_section(
                scene,
                selected_ids,
                clipboard,
                style_clipboard,
                defaults,
                push_snapshot.clone(),
                canvas_mode,
                cursor_world,
                notifications,
            )} {group_section(scene, selected_ids, canvas_mode, push_snapshot.clone(), notifications)}
            {alignment_section(scene, selected_ids, canvas_mode, push_snapshot.clone(), notifications, is_horizontal)}
            {layers_section(scene, selected_ids, push_snapshot.clone(), notifications)}
            <Show when=move || !selected_ids.get().is_empty()>
                <button
                    class=move || {
                        if is_horizontal.get() {
                            format!("{} shrink-0 whitespace-nowrap px-2.5", styles::BTN_TEXT)
                        } else {
                            format!("{} w-full", styles::BTN_TEXT)
                        }
                    }
                    on:click={
                        let on_save_snippet = on_save_snippet.clone();
                        move |_| on_save_snippet()
                    }
                    title="Save the selection as a reusable snippet"
                >
                    <span class="mr-1.5">{icon::save_snippet()}</span>
                    "Save as snippet"
                </button>
            </Show>
        </div>
        {float_picker(active_slot, picker_color, picker_on_change, picker_ref, settings, zone)}
    }
}

fn image_section(
    is_image: Signal<bool>,
    lock_aspect: RwSignal<bool>,
    crop: RwSignal<crate::model::elements::image::ImageCrop>,
    toggle_lock_aspect: Rc<dyn Fn()>,
    set_crop: Rc<dyn Fn(crate::model::elements::image::ImageCrop)>,
    is_horizontal: Signal<bool>,
) -> View {
    let crop_slider =
        |label: &'static str,
         getter: fn(crate::model::elements::image::ImageCrop) -> f64,
         setter: fn(&mut crate::model::elements::image::ImageCrop, f64)| {
            let set_crop = set_crop.clone();
            view! {
                <div class="flex items-center gap-1.5 text-[11px]">
                    <span class="w-3 text-subtle font-medium">{label}</span>
                    <input
                        type="range"
                        min="0"
                        max="80"
                        step="1"
                        class="flex-1 accent-[var(--color-accent)] h-1 cursor-pointer"
                        prop:value=move || format!("{}", (getter(crop.get()) * 100.0).round() as i32)
                        on:input=move |ev| {
                            if let Ok(pct) = event_target_value(&ev).parse::<f64>() {
                                let mut next = crop.get_untracked();
                                setter(&mut next, (pct / 100.0).clamp(0.0, 0.8));
                                set_crop(next);
                            }
                        }
                    />
                    <span class="w-7 text-right font-mono tabular-nums text-[10px] text-subtle">
                        {move || format!("{}%", (getter(crop.get()) * 100.0).round() as i32)}
                    </span>
                </div>
            }
        };

    let reset_crop = {
        let set_crop = set_crop.clone();
        move |_| set_crop(crate::model::elements::image::ImageCrop::default())
    };

    view! {
        <div
            class=move || {
                if is_horizontal.get() {
                    "flex flex-row items-center gap-3 shrink-0"
                } else {
                    "flex flex-col gap-2"
                }
            }
            class:hidden=move || !is_image.get()
        >
            <div class="flex items-center justify-between gap-2">
                <span class=styles::SETTINGS_LABEL>"Aspect ratio"</span>
                <button
                    type="button"
                    class=move || {
                        if lock_aspect.get() {
                            format!("{} h-7 px-2 text-[11px] gap-1", styles::BTN_TEXT_ACTIVE)
                        } else {
                            format!("{} h-7 px-2 text-[11px] gap-1", styles::BTN_TEXT)
                        }
                    }
                    title="Lock image aspect ratio while resizing corners (Shift toggles temporarily)"
                    on:click=move |_| toggle_lock_aspect()
                >
                    <span>
                        {move || {
                            if lock_aspect.get() {
                                icon::lock_small().into_view()
                            } else {
                                icon::unlock_small().into_view()
                            }
                        }}
                    </span>
                    <span>{move || if lock_aspect.get() { "Locked" } else { "Free" }}</span>
                </button>
            </div>

            <div class="flex flex-col gap-1">
                <div class="flex items-center justify-between gap-2">
                    <span class=styles::SETTINGS_LABEL>"Crop"</span>
                    <Show when=move || !crop.get().is_empty()>
                        <button
                            type="button"
                            class="text-[10px] text-accent hover:underline"
                            on:click=reset_crop.clone()
                        >
                            "Reset"
                        </button>
                    </Show>
                </div>
                <div class="flex flex-col gap-1">
                    {crop_slider("L", |c| c.left, |c, v| c.left = v)}
                    {crop_slider("R", |c| c.right, |c, v| c.right = v)}
                    {crop_slider("T", |c| c.top, |c, v| c.top = v)}
                    {crop_slider("B", |c| c.bottom, |c, v| c.bottom = v)}
                </div>
            </div>
        </div>
    }
    .into_view()
}
