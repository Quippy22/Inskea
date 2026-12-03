/// Floating tool dock with drawing tools and utilities.
mod drawing;

pub use drawing::Tool;

use crate::canvas::CanvasMode;
use crate::ui::icon;
use crate::ui::panel_zone::{
    grip_line_horizontal, grip_line_vertical, tools_container_class, DraggedPanel, PanelDrag,
    PanelZone,
};
use crate::ui::styles;
use leptos::*;
use std::rc::Rc;

/// Floating dock with drawing tools, eraser, and drag grip handle.
///
/// The dock can be positioned in any of the four designated zones (Left, Right,
/// Top, Bottom) and adapts its orientation (vertical for sides, horizontal for top/bottom).
#[component]
pub fn Dock(
    selected_tool: RwSignal<Tool>,
    canvas_mode: RwSignal<CanvasMode>,
    #[prop(default = create_rw_signal(PanelZone::Left))] zone: RwSignal<PanelZone>,
    #[prop(default = Signal::derive(|| PanelZone::Left))] shapes_zone: Signal<PanelZone>,
    #[prop(default = Signal::derive(|| PanelZone::Top))] toolbar_zone: Signal<PanelZone>,
    #[prop(default = create_rw_signal(None))] active_drag: RwSignal<
        Option<(DraggedPanel, Option<PanelZone>)>,
    >,
    #[prop(optional)] on_drop_snap: Option<Rc<dyn Fn()>>,
) -> impl IntoView {
    let select_tool = move |tool: Tool| {
        selected_tool.set(tool);
        canvas_mode.set(CanvasMode::Draw);
    };

    let eraser_on = Signal::derive(move || canvas_mode.get() == CanvasMode::Erase);

    let toggle_eraser = move |_| {
        if canvas_mode.get_untracked() == CanvasMode::Erase {
            canvas_mode.set(CanvasMode::Draw);
        } else {
            canvas_mode.set(CanvasMode::Erase);
        }
    };

    let tool_class = move |tool: Tool| -> &'static str {
        if canvas_mode.get() == CanvasMode::Draw && selected_tool.get() == tool {
            styles::BTN_TBAR_ACTIVE
        } else {
            styles::BTN_TBAR_INACTIVE
        }
    };

    const ALL_TOOLS: [Tool; 6] = [
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Line,
        Tool::Arrow,
        Tool::Text,
        Tool::Freehand,
    ];

    fn tool_title(tool: Tool) -> &'static str {
        match tool {
            Tool::Rectangle => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Line => "Line",
            Tool::Arrow => "Arrow",
            Tool::Text => "Text",
            Tool::Freehand => "Freehand",
            Tool::Chart => "Chart",
            Tool::Frame => "Frame",
        }
    }

    fn tool_icon(tool: Tool) -> leptos::View {
        match tool {
            Tool::Rectangle => icon::rect().into_view(),
            Tool::Ellipse => icon::ellipse().into_view(),
            Tool::Line => icon::line().into_view(),
            Tool::Arrow => icon::arrow().into_view(),
            Tool::Text => icon::text().into_view(),
            Tool::Freehand => icon::freehand().into_view(),
            Tool::Chart => icon::chart().into_view(),
            Tool::Frame => icon::frame().into_view(),
        }
    }

    let drag = PanelDrag::new(DraggedPanel::Tools, zone, active_drag, on_drop_snap);
    let dock_ref = drag.panel_ref;
    let grip_ref = drag.grip_ref;

    view! {
        <div
            node_ref=dock_ref
            class=move || tools_container_class(zone.get(), shapes_zone.get(), toolbar_zone.get())
        >
            <div class=move || {
                let layout = if drag.effective_zone.get().is_horizontal() {
                    "flex flex-row items-center gap-0.5"
                } else {
                    "flex flex-col items-center gap-0.5"
                };
                let anim = if drag.is_dragging.get() { "" } else { "transition-all duration-200" };
                format!("{} p-0.5 {} {}", styles::PANEL, layout, anim)
            }>
                <div
                    node_ref=grip_ref
                    class="cursor-grab active:cursor-grabbing p-1.5 text-subtle/60 hover:text-fg select-none rounded flex items-center justify-center transition-colors group"
                    on:pointerdown=move |ev| drag.on_grip_pointerdown(ev)
                    title="Drag to move panel"
                >
                    {move || {
                        if drag.effective_zone.get().is_horizontal() {
                            grip_line_vertical().into_view()
                        } else {
                            grip_line_horizontal().into_view()
                        }
                    }}
                </div>
                {ALL_TOOLS
                    .iter()
                    .map(|&tool| {
                        view! {
                            <button
                                class=move || tool_class(tool)
                                on:click=move |_| select_tool(tool)
                                title=tool_title(tool)
                            >
                                {tool_icon(tool)}
                            </button>
                        }
                    })
                    .collect::<Vec<_>>()}
                <button
                    class=move || {
                        if eraser_on.get() {
                            styles::BTN_TBAR_ACTIVE
                        } else {
                            styles::BTN_TBAR_INACTIVE
                        }
                    }
                    on:click=toggle_eraser
                    title="Eraser"
                >
                    {icon::eraser()}
                </button>
            </div>
        </div>
    }
}
