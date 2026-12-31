use crate::canvas::settings::CanvasSettings;
use crate::canvas::{CanvasMode, CropExportCallback, Viewport};
use crate::document::{DocContext, PendingAction, RequestAction};
use crate::model::{ChartKind, Element, ElementId, Rect, Scene};
use crate::ui::chart_import::ChartImport;
use crate::ui::components::{Dropdown, DropdownItem, IconButton};
use crate::ui::export;
use crate::ui::file_ops;
use crate::ui::icon;
use crate::ui::image_import::ImageImport;
use crate::ui::notify::{self, Notifications};
use crate::ui::panel_zone::{
    grip_line_horizontal, grip_line_vertical, toolbar_container_class, DraggedPanel, PanelDrag,
    PanelZone,
};
use crate::ui::styles;
use crate::util::window_size;
use leptos::*;
use std::rc::Rc;

#[derive(Clone, Copy)]
enum ExportFormat {
    Svg,
    Png,
}

#[derive(Clone, Copy)]
enum ExportScope {
    Canvas,
    Selection,
    Crop,
}

/// Tracks hover state across a menu trigger item and its fly-out submenu panel.
#[derive(Clone, Copy)]
struct SubmenuHover {
    trigger: RwSignal<bool>,
    panel: RwSignal<bool>,
    show: Signal<bool>,
}

impl SubmenuHover {
    fn new() -> Self {
        let trigger = create_rw_signal(false);
        let panel = create_rw_signal(false);
        let show = Signal::derive(move || trigger.get() || panel.get());
        Self {
            trigger,
            panel,
            show,
        }
    }

    fn reset(&self) {
        self.trigger.set(false);
        self.panel.set(false);
    }

    fn render(
        &self,
        label: &'static str,
        items: Vec<DropdownItem>,
        open_left: Signal<bool>,
    ) -> View {
        let trigger = self.trigger;
        let panel = self.panel;
        let show = self.show;
        view! {
            <div
                class="relative"
                on:mouseenter=move |_| trigger.set(true)
                on:mouseleave=move |_| trigger.set(false)
            >
                <button class=styles::MENU_ITEM>
                    <span>{label}</span>
                    {move || {
                        if open_left.get() {
                            icon::chevron_left().into_view()
                        } else {
                            icon::chevron_right().into_view()
                        }
                    }}
                </button>
                <Dropdown
                    show=show
                    on_mouseenter=Rc::new(move || panel.set(true))
                    on_mouseleave=Rc::new(move || panel.set(false))
                    items=items
                    open_left=open_left
                />
            </div>
        }
        .into_view()
    }
}

fn deliver_image(
    fmt: ExportFormat,
    svg: String,
    filename_stem: &str,
    notifications: Notifications,
) {
    match fmt {
        ExportFormat::Svg => {
            export::deliver_svg(svg, format!("{filename_stem}.svg"), notifications)
        }
        ExportFormat::Png => {
            export::deliver_png(svg, format!("{filename_stem}.png"), notifications)
        }
    }
}

fn arm_crop_export(
    export_crop_active: RwSignal<bool>,
    on_crop_export: RwSignal<Option<CropExportCallback>>,
    notifications: Notifications,
    cb: impl Fn(Rect) + 'static,
) {
    on_crop_export.set(Some(Rc::new(cb)));
    export_crop_active.set(true);
    notify::info(
        notifications,
        "Drag on the canvas to choose the export area. Esc cancels.",
    );
}

fn target_frame_id(scene: &Scene, selected: &[ElementId]) -> Option<ElementId> {
    selected
        .iter()
        .copied()
        .find(|&id| {
            scene
                .with_element(id, |el, _| matches!(el, Element::Frame(_)))
                .unwrap_or(false)
        })
        .or_else(|| scene.frames_ordered().first().map(|f| f.data.id))
}

// ── ToolBar component ─────────────────────────────────────────────────

#[component]
pub fn ToolBar<F1, F2>(
    doc: DocContext,
    request_action: RequestAction,
    viewport: RwSignal<Viewport>,
    canvas_mode: RwSignal<CanvasMode>,
    selected_tool: RwSignal<crate::ui::dock::Tool>,
    on_undo: F1,
    on_redo: F2,
    can_undo: Signal<bool>,
    can_redo: Signal<bool>,
    export_crop_active: RwSignal<bool>,
    on_crop_export: RwSignal<Option<CropExportCallback>>,
    shortcuts_open: RwSignal<bool>,
    diagram_import_open: RwSignal<bool>,
    default_style: RwSignal<crate::model::ElementStyle>,
    settings: RwSignal<CanvasSettings>,
    image_import: ImageImport,
    chart_import: ChartImport,
    #[prop(default = create_rw_signal(PanelZone::Top))] zone: RwSignal<PanelZone>,
    #[prop(default = create_rw_signal(None))] active_drag: RwSignal<
        Option<(DraggedPanel, Option<PanelZone>)>,
    >,
    #[prop(optional)] on_drop_snap: Option<Rc<dyn Fn()>>,
) -> impl IntoView
where
    F1: Fn() + 'static,
    F2: Fn() + 'static,
{
    let menu_open = create_rw_signal(false);

    let file_sub = SubmenuHover::new();
    let tools_sub = SubmenuHover::new();
    let import_sub = SubmenuHover::new();
    let export_sub = SubmenuHover::new();

    let on_home = move || viewport.set(Viewport::default());

    let close_menu = move || {
        menu_open.set(false);
        file_sub.reset();
        tools_sub.reset();
        import_sub.reset();
        export_sub.reset();
    };

    // ── File & import actions ──────────────────────────────────────────

    let on_new = {
        let doc = doc.clone();
        let request_action = request_action.clone();
        move || {
            close_menu();
            let doc = doc.clone();
            request_action(PendingAction {
                label: "start a new drawing",
                run: Rc::new(move || file_ops::file_new(doc.clone())),
            });
        }
    };
    let on_save_as = {
        let doc = doc.clone();
        move || {
            close_menu();
            file_ops::file_save_as(doc.clone());
        }
    };
    let on_save = {
        let doc = doc.clone();
        move || {
            close_menu();
            file_ops::file_save(doc.clone());
        }
    };
    let on_open = {
        let doc = doc.clone();
        move || {
            close_menu();
            let doc = doc.clone();
            request_action(PendingAction {
                label: "open another drawing",
                run: Rc::new(move || file_ops::file_open(doc.clone())),
            });
        }
    };
    let on_import = {
        let doc = doc.clone();
        let push_snapshot = image_import.push_snapshot.clone();
        move || {
            close_menu();
            file_ops::import_drawing(doc.clone(), viewport, canvas_mode, push_snapshot.clone());
        }
    };
    let on_import_image = {
        let image_import = image_import.clone();
        move || {
            close_menu();
            image_import.pick();
        }
    };
    let on_import_svg = {
        let doc = doc.clone();
        let image_import = image_import.clone();
        let push_snapshot = image_import.push_snapshot.clone();
        move || {
            close_menu();
            crate::ui::diagram_import::pick_svg_file(
                doc.clone(),
                viewport,
                canvas_mode,
                default_style,
                image_import.clone(),
                push_snapshot.clone(),
            );
        }
    };
    let on_import_diagram = move || {
        close_menu();
        diagram_import_open.set(true);
    };

    // ── Export actions ─────────────────────────────────────────────────

    let on_export_skea = {
        let doc = doc.clone();
        move || {
            close_menu();
            export::export_skea(&doc);
        }
    };

    let on_export = Rc::new({
        let doc = doc.clone();
        move |fmt: ExportFormat, scope: ExportScope| {
            close_menu();
            let notifications = doc.notifications;
            let bg = settings.get_untracked().theme;
            let stem = export::document_stem(doc.saved_path.get_untracked().as_deref(), "canvas");

            match scope {
                ExportScope::Crop => {
                    let scene = doc.scene;
                    let filename_stem = format!("{stem}-area");
                    arm_crop_export(
                        export_crop_active,
                        on_crop_export,
                        notifications,
                        move |rect| {
                            close_menu();
                            let svg =
                                scene.with_untracked(|s| export::scene_to_svg_crop(s, rect, bg));
                            deliver_image(fmt, svg, &filename_stem, notifications);
                        },
                    );
                }
                ExportScope::Selection => {
                    let selected = doc.selected_ids.get_untracked();
                    if selected.is_empty() {
                        notify::error(notifications, "Nothing selected to export.");
                        return;
                    }
                    let filename_stem = format!("{stem}-selection");
                    let vp = viewport.get_untracked();
                    let svg = doc.scene.with_untracked(|s| {
                        export::scene_to_svg(s, &vp, window_size(), Some(&selected), bg)
                    });
                    if svg.is_empty() {
                        notify::error(notifications, "Nothing to export.");
                        return;
                    }
                    deliver_image(fmt, svg, &filename_stem, notifications);
                }
                ExportScope::Canvas => {
                    let vp = viewport.get_untracked();
                    let svg = doc
                        .scene
                        .with_untracked(|s| export::scene_to_svg(s, &vp, window_size(), None, bg));
                    deliver_image(fmt, svg, &stem, notifications);
                }
            }
        }
    });

    let on_export_frame = Rc::new({
        let doc = doc.clone();
        move |fmt: ExportFormat| {
            close_menu();
            let bg = settings.get_untracked().theme;
            let notifications = doc.notifications;
            let selected = doc.selected_ids.get_untracked();
            doc.scene
                .with_untracked(|s| match target_frame_id(s, &selected) {
                    Some(fid) => export::export_frame(
                        s,
                        fid,
                        matches!(fmt, ExportFormat::Png),
                        bg,
                        notifications,
                    ),
                    None => notify::error(notifications, "No frames in the drawing to export."),
                });
        }
    });

    let on_export_all_frames_pdf = {
        let doc = doc.clone();
        move || {
            close_menu();
            let bg = settings.get_untracked().theme;
            doc.scene
                .with_untracked(|s| export::export_all_frames_pdf(s, bg, doc.notifications));
        }
    };

    let on_export_frame_pdf = {
        let doc = doc.clone();
        move || {
            close_menu();
            let bg = settings.get_untracked().theme;
            let notifications = doc.notifications;
            let selected = doc.selected_ids.get_untracked();
            doc.scene
                .with_untracked(|s| match target_frame_id(s, &selected) {
                    Some(fid) => export::export_frame_pdf(s, fid, bg, notifications),
                    None => notify::error(notifications, "No frames in the drawing to export."),
                });
        }
    };

    let on_export_canvas_pdf = Rc::new({
        let doc = doc.clone();
        move |scope: ExportScope| {
            close_menu();
            let stem = export::document_stem(doc.saved_path.get_untracked().as_deref(), "canvas");
            let bg = settings.get_untracked().theme;
            let notifications = doc.notifications;

            if matches!(scope, ExportScope::Crop) {
                let scene = doc.scene;
                let default_name = format!("{stem}-area.pdf");
                arm_crop_export(
                    export_crop_active,
                    on_crop_export,
                    notifications,
                    move |rect| {
                        scene.with_untracked(|s| {
                            export::export_crop_pdf(
                                s,
                                rect,
                                bg,
                                default_name.clone(),
                                notifications,
                            );
                        });
                    },
                );
                return;
            }

            let vp = viewport.get_untracked();
            let screen = window_size();
            let selected = doc.selected_ids.get_untracked();
            let (selected_ref, filename) = match scope {
                ExportScope::Selection => {
                    if selected.is_empty() {
                        notify::error(notifications, "Nothing selected to export.");
                        return;
                    }
                    (Some(selected.as_slice()), format!("{stem}-selection.pdf"))
                }
                _ => (None, format!("{stem}.pdf")),
            };
            doc.scene.with_untracked(|s| {
                export::export_canvas_pdf_named(
                    s,
                    &vp,
                    screen,
                    selected_ref,
                    bg,
                    filename,
                    notifications,
                );
            });
        }
    });

    // ── Dropdown item lists ────────────────────────────────────────────

    let file_items: Vec<DropdownItem> = vec![
        DropdownItem::Action {
            label: "New",
            on_click: Rc::new(on_new),
        },
        DropdownItem::Action {
            label: "Save",
            on_click: Rc::new(on_save),
        },
        DropdownItem::Action {
            label: "Save As",
            on_click: Rc::new(on_save_as),
        },
        DropdownItem::Action {
            label: "Open",
            on_click: Rc::new(on_open),
        },
    ];

    let tools_items: Vec<DropdownItem> = vec![
        DropdownItem::Action {
            label: "Chart",
            on_click: Rc::new({
                let ci = chart_import.clone();
                move || {
                    close_menu();
                    ci.start_draw_chart(ChartKind::Bar);
                }
            }),
        },
        DropdownItem::Action {
            label: "Frame",
            on_click: Rc::new(move || {
                close_menu();
                selected_tool.set(crate::ui::dock::Tool::Frame);
                canvas_mode.set(CanvasMode::Draw);
            }),
        },
    ];

    let import_items: Vec<DropdownItem> = vec![
        DropdownItem::Action {
            label: "Drawing",
            on_click: Rc::new(on_import),
        },
        DropdownItem::Action {
            label: "Image",
            on_click: Rc::new(on_import_image),
        },
        DropdownItem::Action {
            label: "SVG (Vector)…",
            on_click: Rc::new(on_import_svg),
        },
        DropdownItem::Action {
            label: "Mermaid / Markdown…",
            on_click: Rc::new(on_import_diagram),
        },
        DropdownItem::Action {
            label: "CSV / Data (Chart)",
            on_click: Rc::new(move || {
                close_menu();
                chart_import.pick_csv();
            }),
        },
    ];

    let image_export_items = |fmt: ExportFormat| -> Vec<DropdownItem> {
        vec![
            DropdownItem::Action {
                label: "Full canvas",
                on_click: Rc::new({
                    let f = on_export.clone();
                    move || f(fmt, ExportScope::Canvas)
                }),
            },
            DropdownItem::Action {
                label: "Selection",
                on_click: Rc::new({
                    let f = on_export.clone();
                    move || f(fmt, ExportScope::Selection)
                }),
            },
            DropdownItem::Action {
                label: "Selected area",
                on_click: Rc::new({
                    let f = on_export.clone();
                    move || f(fmt, ExportScope::Crop)
                }),
            },
            DropdownItem::Action {
                label: "Frame",
                on_click: Rc::new({
                    let f = on_export_frame.clone();
                    move || f(fmt)
                }),
            },
        ]
    };

    let on_copy_selection = Rc::new({
        let doc = doc.clone();
        move |fmt: ExportFormat| {
            close_menu();
            let bg = settings.get_untracked().theme;
            let vp = viewport.get_untracked();
            let selected = doc.selected_ids.get_untracked();
            doc.scene.with_untracked(|s| match fmt {
                ExportFormat::Png => export::copy_selection_png(
                    s,
                    &vp,
                    window_size(),
                    &selected,
                    bg,
                    doc.notifications,
                ),
                ExportFormat::Svg => export::copy_selection_svg(
                    s,
                    &vp,
                    window_size(),
                    &selected,
                    bg,
                    doc.notifications,
                ),
            });
        }
    });

    let export_items: Vec<DropdownItem> = vec![
        DropdownItem::Action {
            label: "Export .skea",
            on_click: Rc::new(on_export_skea),
        },
        DropdownItem::Separator,
        DropdownItem::Submenu {
            label: "Clipboard",
            items: vec![
                DropdownItem::Action {
                    label: "Copy selection as PNG",
                    on_click: Rc::new({
                        let f = on_copy_selection.clone();
                        move || f(ExportFormat::Png)
                    }),
                },
                DropdownItem::Action {
                    label: "Copy selection as SVG",
                    on_click: Rc::new({
                        let f = on_copy_selection.clone();
                        move || f(ExportFormat::Svg)
                    }),
                },
            ],
        },
        DropdownItem::Submenu {
            label: "PNG",
            items: image_export_items(ExportFormat::Png),
        },
        DropdownItem::Submenu {
            label: "SVG",
            items: image_export_items(ExportFormat::Svg),
        },
        DropdownItem::Submenu {
            label: "PDF",
            items: vec![
                DropdownItem::Action {
                    label: "All Frames (Gallery)",
                    on_click: Rc::new(on_export_all_frames_pdf),
                },
                DropdownItem::Action {
                    label: "Frame",
                    on_click: Rc::new(on_export_frame_pdf),
                },
                DropdownItem::Action {
                    label: "Full canvas",
                    on_click: Rc::new({
                        let f = on_export_canvas_pdf.clone();
                        move || f(ExportScope::Canvas)
                    }),
                },
                DropdownItem::Action {
                    label: "Selection",
                    on_click: Rc::new({
                        let f = on_export_canvas_pdf.clone();
                        move || f(ExportScope::Selection)
                    }),
                },
                DropdownItem::Action {
                    label: "Selected area",
                    on_click: Rc::new(move || on_export_canvas_pdf(ExportScope::Crop)),
                },
            ],
        },
    ];

    let drag = PanelDrag::new(DraggedPanel::Toolbar, zone, active_drag, on_drop_snap);
    let toolbar_ref = drag.panel_ref;
    let grip_ref = drag.grip_ref;
    let effective_zone = drag.effective_zone;
    let submenu_open_left = Signal::derive(move || effective_zone.get() == PanelZone::Right);
    let zoom_pct = create_memo(move |_| (viewport.get().zoom * 100.0).round() as i64);

    let menu_dropdown_class = move || {
        match effective_zone.get() {
        PanelZone::Top => styles::MENU_DROPDOWN,
        PanelZone::Bottom => "absolute bottom-full right-0 mb-1 z-50 min-w-40 rounded-lg bg-panel/95 backdrop-blur-sm border border-border shadow-xl py-1 pointer-events-auto",
        PanelZone::Left => "absolute top-0 left-full ml-1 z-50 min-w-40 rounded-lg bg-panel/95 backdrop-blur-sm border border-border shadow-xl py-1 pointer-events-auto",
        PanelZone::Right => "absolute top-0 right-full mr-1 z-50 min-w-40 rounded-lg bg-panel/95 backdrop-blur-sm border border-border shadow-xl py-1 pointer-events-auto",
    }
    };

    let btn = move |mode: CanvasMode| -> &'static str {
        if canvas_mode.get() == mode {
            styles::BTN_TBAR_ACTIVE
        } else {
            styles::BTN_TBAR_INACTIVE
        }
    };

    view! {
        <div
            node_ref=toolbar_ref
            class=move || toolbar_container_class(zone.get())
        >
            <div class=move || {
                let dir = if effective_zone.get().is_horizontal() {
                    "flex-row"
                } else {
                    "flex-col"
                };
                let anim = if drag.is_dragging.get() { "" } else { "transition-all duration-200" };
                format!("flex items-center gap-0.5 rounded-lg bg-panel/80 backdrop-blur-sm border border-border panel-glow pointer-events-auto p-0.5 {dir} {anim}")
            }>
                <div
                    node_ref=grip_ref
                    class="cursor-grab active:cursor-grabbing p-1.5 text-subtle/60 hover:text-fg select-none rounded flex items-center justify-center transition-colors group"
                    on:pointerdown=move |ev| drag.on_grip_pointerdown(ev)
                    title="Drag to move toolbar"
                >
                    {move || {
                        if effective_zone.get().is_horizontal() {
                            grip_line_vertical().into_view()
                        } else {
                            grip_line_horizontal().into_view()
                        }
                    }}
                </div>
                <button
                    class=move || btn(CanvasMode::Pan)
                    on:click=move |_| canvas_mode.set(CanvasMode::Pan)
                    title="Hand / Pan"
                >
                    {icon::hand()}
                </button>
                <button
                    class=move || btn(CanvasMode::Select)
                    on:click=move |_| canvas_mode.set(CanvasMode::Select)
                    title="Select"
                >
                    {icon::cursor()}
                </button>
                <button
                    class=move || btn(CanvasMode::Draw)
                    on:click=move |_| canvas_mode.set(CanvasMode::Draw)
                    title="Draw"
                >
                    {icon::pencil()}
                </button>
                <IconButton on_click=on_home title="Home" class=styles::BTN_GHOST>
                    {icon::home()}
                </IconButton>
                <button
                    class=styles::BTN_GHOST
                    class:opacity-40=move || !can_undo.get()
                    class:cursor-not-allowed=move || !can_undo.get()
                    on:click=move |_| on_undo()
                    title="Undo"
                >
                    {icon::undo()}
                </button>
                <button
                    class="flex items-center justify-center h-8 rounded-md text-xs text-subtle hover:text-fg transition-colors tabular-nums min-w-[2.5rem]"
                    on:click=move |_| viewport.update(|vp| vp.zoom = 1.0)
                    title="Reset zoom to 100%"
                >
                    {move || format!("{}%", zoom_pct.get())}
                </button>
                <button
                    class=styles::BTN_GHOST
                    class:opacity-40=move || !can_redo.get()
                    class:cursor-not-allowed=move || !can_redo.get()
                    on:click=move |_| on_redo()
                    title="Redo"
                >
                    {icon::redo()}
                </button>
                <div class="relative">
                    <button
                        class=styles::BTN_GHOST
                        on:click=move |_| {
                            if menu_open.get_untracked() {
                                close_menu();
                            } else {
                                menu_open.set(true);
                            }
                        }
                        title="Menu"
                    >
                        {icon::menu()}
                    </button>
                    {move || {
                        if !menu_open.get() {
                            return view! {}.into_view();
                        }
                        view! {
                            <>
                                <div
                                    class="fixed inset-0 z-40"
                                    on:click=move |_| close_menu()
                                ></div>
                                <div class=menu_dropdown_class>
                                    {file_sub.render("File", file_items.clone(), submenu_open_left)}
                                    {tools_sub.render("Tools", tools_items.clone(), submenu_open_left)}
                                    {import_sub.render("Import", import_items.clone(), submenu_open_left)}
                                    {export_sub.render("Export", export_items.clone(), submenu_open_left)}
                                    <button
                                        class=styles::MENU_ITEM
                                        on:click=move |_| {
                                            close_menu();
                                            shortcuts_open.set(true);
                                        }
                                    >
                                        <span>"Help"</span>
                                    </button>
                                </div>
                            </>
                        }
                        .into_view()
                    }}
                </div>
            </div>
        </div>
    }
}
