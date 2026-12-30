use crate::model::elements::text::MIN_FONT_SIZE;
use crate::model::ConnectorVariant;
use crate::ui::components::styling_panel::utils::uniform_icon_seg;
use crate::ui::components::NumberSlider;
use crate::ui::{icon, styles};
use leptos::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConnectorLabelAnchor {
    Start,
    Mid,
    End,
}

impl ConnectorLabelAnchor {
    pub fn from_position(pos: f64) -> Self {
        if pos < 0.35 {
            Self::Start
        } else if pos > 0.65 {
            Self::End
        } else {
            Self::Mid
        }
    }

    pub fn to_position(self) -> f64 {
        match self {
            Self::Start => 0.2,
            Self::Mid => 0.5,
            Self::End => 0.8,
        }
    }
}

fn variant_icon(variant: ConnectorVariant) -> View {
    match variant {
        ConnectorVariant::Direct => icon::connector_direct().into_view(),
        ConnectorVariant::Curved => icon::connector_curved().into_view(),
        ConnectorVariant::Straight => icon::connector_straight().into_view(),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn connector_section(
    is_connector: Signal<bool>,
    local_variant: RwSignal<ConnectorVariant>,
    set_variant: Rc<dyn Fn(ConnectorVariant)>,
    has_label: Signal<bool>,
    label_anchor: RwSignal<ConnectorLabelAnchor>,
    set_label_anchor: Rc<dyn Fn(ConnectorLabelAnchor)>,
    label_font_size: RwSignal<f64>,
    set_label_font_size: Rc<dyn Fn(f64)>,
) -> impl IntoView {
    let options: &[(ConnectorVariant, &str)] = &[
        (ConnectorVariant::Direct, "Direct"),
        (ConnectorVariant::Curved, "Curved"),
        (ConnectorVariant::Straight, "Straight"),
    ];
    let anchor_opts: &[(ConnectorLabelAnchor, &str)] = &[
        (ConnectorLabelAnchor::Start, "Start"),
        (ConnectorLabelAnchor::Mid, "Mid"),
        (ConnectorLabelAnchor::End, "End"),
    ];
    let last_anchor = anchor_opts.len() - 1;

    view! {
        <div class="shrink-0 flex flex-col gap-2" class:hidden=move || !is_connector.get()>
            <div>
                <div class=styles::SETTINGS_LABEL class:mb-1=move || true>
                    "Connector routing"
                </div>
                {uniform_icon_seg(
                    options,
                    Signal::derive(move || local_variant.get()),
                    set_variant,
                    variant_icon,
                )}
            </div>
            <div class="flex flex-col gap-2" class:hidden=move || !has_label.get()>
                <div>
                    <div class=styles::SETTINGS_LABEL class:mb-1=move || true>
                        "Label position"
                    </div>
                    <div class="flex rounded-md border border-border overflow-hidden">
                        {anchor_opts
                            .iter()
                            .enumerate()
                            .map(|(i, (val, label))| {
                                let is_last = i == last_anchor;
                                let val = *val;
                                let set_anchor = set_label_anchor.clone();
                                view! {
                                    <button
                                        class=move || {
                                            if label_anchor.get() == val {
                                                styles::SEG_BTN_ACTIVE
                                            } else {
                                                styles::SEG_BTN_INACTIVE
                                            }
                                        }
                                        class:border-r=move || !is_last
                                        class:border-border=move || !is_last
                                        on:click=move |_| set_anchor(val)
                                    >
                                        {*label}
                                    </button>
                                }
                            })
                            .collect_view()}
                    </div>
                </div>
                <NumberSlider
                    value=label_font_size
                    min=MIN_FONT_SIZE
                    max=72.0
                    increment=1.0
                    label="Label size"
                    on_change=set_label_font_size
                />
            </div>
        </div>
    }
}
