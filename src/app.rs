use std::rc::Rc;

use crate::canvas::settings::CanvasSettings;
use crate::canvas::{Canvas, CanvasMode, CropExportCallback, PendingPlacement, Viewport};
use crate::document::{DocContext, PendingAction, RequestAction};
use crate::edit_ops::Clipboard;
use crate::history::History;
use crate::hotkeys::{register_hotkeys, HotkeysContext};
use crate::lifecycle;
use crate::model::{
    ChartStyle, Color, ConnectorVariant, Element, ElementId, ElementStyle, FrameStyle, LineStyle,
    Point, Scene,
};
use crate::paste_drop;
use crate::tauri_bridge;
use crate::ui::chart_import::ChartImport;
use crate::ui::components::{StylingPanel, StylingPanelContext};
use crate::ui::dock::{Dock, Tool};
use crate::ui::image_import::ImageImport;
use crate::ui::notify::Toasts;
use crate::ui::styles;
use crate::ui::{
    align_dragged_panel, animate_snap_transition, clean_dragged_panel, detect_snap_zone, file_ops,
    grip_line_horizontal, grip_line_vertical, shapes_container_class, CanvasStatus,
    CatalogueContext, CatalogueContextMenu, CatalogueTab, ChartDataEditor, DeleteUndoBanner,
    DraggedPanel, FrameReaderOverlay, FramesContext, FramesContextMenu, MainMenu, MainMenuButton,
    MainMenuContext, OpeningScreen, PanelSnapHighlight, PanelZone, SaveSnippetDialog,
    SelectionContextMenu, SettingsPanel, ShortcutsModal, ThemePicker, ToolBar,
    UnsavedChangesDialog, WelcomeOverlay, WhatsNewModal,
};
use crate::util::window_size;
use leptos::*;

#[component]
pub fn App() -> impl IntoView {
    let cursor_screen = create_rw_signal((0.0_f64, 0.0_f64));
    let cursor_world = create_rw_signal(Point::new(0.0, 0.0));
    let viewport = create_rw_signal(Viewport::default());

    let selected_tool = create_rw_signal(Tool::Rectangle);
    let canvas_mode = create_rw_signal(CanvasMode::Select);

    let scene = create_rw_signal(Scene::new());
    let selected_ids = create_rw_signal(Vec::<ElementId>::new());
    let shortcuts_open = create_rw_signal(false);
    let theme_open = create_rw_signal(false);
    let whats_new_open = create_rw_signal(false);
    let main_menu_open = create_rw_signal(false);

    {
        let current_version = env!("CARGO_PKG_VERSION");
        let last_seen = crate::storage::load_last_seen_version();
        if last_seen.as_deref() != Some(current_version) {
            whats_new_open.set(true);
            crate::storage::save_last_seen_version(current_version);
        }
    }

    let export_crop_active = create_rw_signal(false);
    let on_crop_export = create_rw_signal::<Option<CropExportCallback>>(None);
    let on_text_commit = create_rw_signal::<Option<Rc<dyn Fn()>>>(None);

    let settings = create_rw_signal(CanvasSettings::default());
    let save_dir = create_rw_signal::<Option<String>>(None);
    let clipboard = create_rw_signal(Clipboard::default());

    let tools_zone = create_rw_signal(settings.get_untracked().tools_zone);
    let shapes_zone = create_rw_signal(settings.get_untracked().shapes_zone);
    let toolbar_zone = create_rw_signal(settings.get_untracked().toolbar_zone);
    let active_drag = create_rw_signal::<Option<(DraggedPanel, Option<PanelZone>)>>(None);

    if let Some((tz, sz, tb)) = crate::storage::load_panel_zones() {
        tools_zone.set(tz);
        shapes_zone.set(sz);
        toolbar_zone.set(tb);
        settings.update(|s| {
            s.tools_zone = tz;
            s.shapes_zone = sz;
            s.toolbar_zone = tb;
        });
    }

    let on_panel_zone_changed: Rc<dyn Fn()> = Rc::new(move || {
        let tz = tools_zone.get_untracked();
        let sz = shapes_zone.get_untracked();
        let tb = toolbar_zone.get_untracked();
        settings.update(|s| {
            s.tools_zone = tz;
            s.shapes_zone = sz;
            s.toolbar_zone = tb;
        });
        crate::storage::save_panel_zones(tz, sz, tb);
    });

    create_effect(move |_| {
        let s = settings.get();
        if tools_zone.get_untracked() != s.tools_zone {
            tools_zone.set(s.tools_zone);
        }
        if shapes_zone.get_untracked() != s.shapes_zone {
            shapes_zone.set(s.shapes_zone);
        }
        if toolbar_zone.get_untracked() != s.toolbar_zone {
            toolbar_zone.set(s.toolbar_zone);
        }
    });

    let is_shapes_dragging = create_rw_signal(false);
    let shapes_grab_ratio = create_rw_signal((0.5f64, 0.5f64));
    let shapes_panel_ref = create_node_ref::<html::Div>();
    let shapes_grip_ref = create_node_ref::<html::Div>();

    let shapes_effective_zone = Signal::derive(move || {
        if let Some((DraggedPanel::Shapes, Some(target))) = active_drag.get() {
            target
        } else {
            shapes_zone.get()
        }
    });

    let on_shapes_grip_pointerdown = move |ev: web_sys::PointerEvent| {
        if ev.button() != 0 {
            return;
        }
        ev.prevent_default();
        ev.stop_propagation();

        let cx = ev.client_x() as f64;
        let cy = ev.client_y() as f64;

        if let (Some(panel_div), Some(grip_div)) = (shapes_panel_ref.get(), shapes_grip_ref.get()) {
            let grip_raw: &web_sys::HtmlElement = &grip_div;
            let panel_raw: &web_sys::HtmlElement = &panel_div;
            let grip_rect = grip_raw.get_bounding_client_rect();
            let rx = if grip_rect.width() > 0.0 {
                ((cx - grip_rect.left()) / grip_rect.width()).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let ry = if grip_rect.height() > 0.0 {
                ((cy - grip_rect.top()) / grip_rect.height()).clamp(0.0, 1.0)
            } else {
                0.5
            };
            shapes_grab_ratio.set((rx, ry));
            align_dragged_panel(panel_raw, grip_raw, cx, cy, rx, ry);
        }

        is_shapes_dragging.set(true);
        active_drag.set(Some((DraggedPanel::Shapes, None)));
    };

    let _ = window_event_listener(leptos::ev::pointermove, move |ev: web_sys::PointerEvent| {
        if !is_shapes_dragging.get_untracked() {
            return;
        }
        let cx = ev.client_x() as f64;
        let cy = ev.client_y() as f64;
        let (rx, ry) = shapes_grab_ratio.get_untracked();

        let win_size = window_size();
        let snap = detect_snap_zone(cx, cy, win_size.x, win_size.y);
        let prev_snap = match active_drag.get_untracked() {
            Some((DraggedPanel::Shapes, s)) => s,
            _ => None,
        };
        let snap_changed = snap != prev_snap;

        if let (Some(panel_div), Some(grip_div)) = (shapes_panel_ref.get(), shapes_grip_ref.get()) {
            let panel_raw: &web_sys::HtmlElement = &panel_div;
            let grip_raw: &web_sys::HtmlElement = &grip_div;
            align_dragged_panel(panel_raw, grip_raw, cx, cy, rx, ry);

            if snap_changed {
                active_drag.set(Some((DraggedPanel::Shapes, snap)));
                let panel_clone = panel_raw.clone();
                let grip_clone = grip_raw.clone();
                leptos::leptos_dom::helpers::request_animation_frame(move || {
                    align_dragged_panel(&panel_clone, &grip_clone, cx, cy, rx, ry);
                });
            }
        } else if snap_changed {
            active_drag.set(Some((DraggedPanel::Shapes, snap)));
        }
    });

    {
        let on_panel_zone_changed = on_panel_zone_changed.clone();
        let _ = window_event_listener(leptos::ev::pointerup, move |_ev: web_sys::PointerEvent| {
            if !is_shapes_dragging.get_untracked() {
                return;
            }
            is_shapes_dragging.set(false);

            let target_zone = match active_drag.get_untracked() {
                Some((DraggedPanel::Shapes, Some(target))) => Some(target),
                _ => None,
            };

            if let Some(div) = shapes_panel_ref.get() {
                let raw: &web_sys::HtmlElement = &div;
                let from_rect = clean_dragged_panel(raw);

                if let Some(new_zone) = target_zone {
                    if new_zone != shapes_zone.get_untracked() {
                        shapes_zone.set(new_zone);
                        on_panel_zone_changed();
                    }
                }
                active_drag.set(None);

                animate_snap_transition(raw, &from_rect);
            } else {
                active_drag.set(None);
            }
        });
    }

    // ── Undo / Redo History ──────────────────────────────────────────────
    let history = History::new(scene);
    let push_snapshot = history.push_snapshot_cb();
    let discard_snapshot = history.discard_snapshot_cb();
    let reset_history = history.reset_cb();
    let can_undo = history.can_undo();
    let can_redo = history.can_redo();
    let do_undo = move || history.undo();
    let do_redo = move || history.redo();

    let saved_path = create_rw_signal::<Option<String>>(None);
    let baseline = create_rw_signal(Scene::new());
    let dirty = create_rw_signal(false);
    let notifications = create_rw_signal(Vec::new());
    let pending_placement = create_rw_signal::<Option<PendingPlacement>>(None);

    let catalogue = CatalogueContext {
        open: create_rw_signal(false),
        tab: create_rw_signal(CatalogueTab::Local),
        scene,
        selected_ids,
        viewport,
        canvas_mode,
        cursor_world,
        pending_placement,
        push_snapshot: push_snapshot.clone(),
        notifications,
        settings,
        pending: create_rw_signal(None),
        pending_name: create_rw_signal(String::new()),
        globals: create_rw_signal(Vec::new()),
        loading: create_rw_signal(false),
        menu: create_rw_signal(None),
        selection_menu: create_rw_signal(None),
    };
    catalogue.refresh_globals();

    let frames = FramesContext {
        open: create_rw_signal(false),
        scene,
        selected_ids,
        viewport,
        canvas_mode,
        selected_tool,
        push_snapshot: push_snapshot.clone(),
        notifications,
        settings,
        renaming_id: create_rw_signal(None),
        rename_draft: create_rw_signal(String::new()),
        read_mode_index: create_rw_signal(None),
        menu: create_rw_signal(None),
    };

    let on_save_snippet: Rc<dyn Fn()> = {
        let catalogue = catalogue.clone();
        Rc::new(move || catalogue.begin_save())
    };
    let on_canvas_menu: Rc<dyn Fn(f64, f64)> = {
        let selection_menu = catalogue.selection_menu;
        Rc::new(move |x, y| selection_menu.set(Some((x, y))))
    };

    let is_tauri = tauri_bridge::is_tauri();
    let clear_autosave = Rc::new(move || {
        if !is_tauri {
            crate::storage::clear_autosave();
        }
    });

    let doc = DocContext {
        scene,
        saved_path,
        selected_ids,
        baseline,
        dirty,
        show_welcome: create_rw_signal(true),
        notifications,
        generation: create_rw_signal(0_u32),
        reset_history,
        clear_autosave,
    };

    // ── Default styles for new shapes ────────────────────────────────────
    let default_style = create_rw_signal(ElementStyle {
        stroke_color: Color::new(Color::WHITE),
        ..Default::default()
    });
    let default_line_style = create_rw_signal(LineStyle::default());
    let default_connector_variant = create_rw_signal(ConnectorVariant::default());
    let default_chart_style = create_rw_signal(ChartStyle::default());
    let default_frame_style = create_rw_signal(FrameStyle::default());
    let chart_editing_id = create_rw_signal::<Option<ElementId>>(None);

    let image_import = ImageImport {
        doc: doc.clone(),
        viewport,
        canvas_mode,
        push_snapshot: push_snapshot.clone(),
    };
    let chart_import = ChartImport {
        doc: doc.clone(),
        viewport,
        canvas_mode,
        selected_tool,
        default_style,
        default_chart_style,
        push_snapshot: push_snapshot.clone(),
    };

    paste_drop::register_file_drop(
        is_tauri,
        doc.clone(),
        image_import.clone(),
        chart_import.clone(),
        push_snapshot.clone(),
    );
    paste_drop::register_paste(
        doc.clone(),
        image_import.clone(),
        chart_import.clone(),
        viewport,
        cursor_world,
        canvas_mode,
        default_style,
        clipboard,
        push_snapshot.clone(),
    );

    // ── Unsaved-changes confirmation guard ───────────────────────────────
    let pending_action = create_rw_signal::<Option<PendingAction>>(None);
    let request_action: RequestAction = {
        let doc = doc.clone();
        Rc::new(move |action: PendingAction| {
            if doc.is_dirty_now() {
                pending_action.set(Some(action));
            } else {
                (action.run)();
            }
        })
    };

    lifecycle::register_close_and_open_guards(
        is_tauri,
        doc.clone(),
        request_action.clone(),
        on_text_commit,
        main_menu_open,
    );

    let dialog_save = {
        let doc = doc.clone();
        Callback::new(move |_: ()| {
            let doc = doc.clone();
            file_ops::file_save_with(
                doc,
                Rc::new(move |saved| {
                    if let Some(action) = pending_action.get_untracked() {
                        if saved {
                            pending_action.set(None);
                            (action.run)();
                        }
                    }
                }),
            );
        })
    };
    let dialog_discard = Callback::new(move |_: ()| {
        if let Some(action) = pending_action.get_untracked() {
            pending_action.set(None);
            (action.run)();
        }
    });
    let dialog_cancel = Callback::new(move |_: ()| pending_action.set(None));

    let main_menu = MainMenuContext::new(
        main_menu_open,
        doc.clone(),
        request_action.clone(),
        settings,
        save_dir,
        theme_open,
        shortcuts_open,
        whats_new_open,
    );
    let main_menu_settings_open = main_menu.settings_open;
    let main_menu_pending_delete = main_menu.pending_delete;

    let snippet_open = catalogue.pending;
    let read_mode_index = frames.read_mode_index;
    let modal_open = Signal::derive(move || {
        pending_action.get().is_some()
            || theme_open.get()
            || snippet_open.get().is_some()
            || read_mode_index.get().is_some()
            || whats_new_open.get()
            || main_menu_open.get()
    });
    {
        let catalogue_escape = catalogue.clone();
        let frames_escape = frames.clone();
        let main_menu_escape = main_menu.clone();
        let _ = window_event_listener(leptos::ev::keydown, move |ev: leptos::ev::KeyboardEvent| {
            if ev.key() != "Escape" {
                return;
            }
            if pending_action.get_untracked().is_some() {
                ev.prevent_default();
                dialog_cancel.call(());
            } else if shortcuts_open.get_untracked() {
                ev.prevent_default();
                shortcuts_open.set(false);
            } else if whats_new_open.get_untracked() {
                ev.prevent_default();
                whats_new_open.set(false);
            } else if theme_open.get_untracked() {
                ev.prevent_default();
                theme_open.set(false);
            } else if main_menu_pending_delete.get_untracked().is_some() {
                ev.prevent_default();
                main_menu_pending_delete.set(None);
            } else if main_menu_escape.dismiss_card_menu() {
                ev.prevent_default();
            } else if main_menu_settings_open.get_untracked() {
                ev.prevent_default();
                main_menu_settings_open.set(false);
            } else if main_menu_open.get_untracked() {
                ev.prevent_default();
                main_menu_escape.close_menu();
            } else if catalogue_escape.pending.get_untracked().is_some() {
                ev.prevent_default();
                catalogue_escape.cancel_save();
            } else if catalogue_escape.menu.get_untracked().is_some() {
                ev.prevent_default();
                catalogue_escape.menu.set(None);
            } else if frames_escape.menu.get_untracked().is_some() {
                ev.prevent_default();
                frames_escape.menu.set(None);
            } else if catalogue_escape.selection_menu.get_untracked().is_some() {
                ev.prevent_default();
                catalogue_escape.selection_menu.set(None);
            }
        });
    }

    let snippet_local = {
        let catalogue = catalogue.clone();
        Callback::new(move |_: ()| catalogue.save_local())
    };
    let snippet_global = {
        let catalogue = catalogue.clone();
        Callback::new(move |_: ()| catalogue.save_global())
    };
    let snippet_cancel = {
        let catalogue = catalogue.clone();
        Callback::new(move |_: ()| catalogue.cancel_save())
    };

    lifecycle::register_window_title_and_dirty_check(doc.clone());

    let ctx = HotkeysContext {
        canvas_mode,
        selected_tool,
        doc: doc.clone(),
        main_menu: main_menu.clone(),
        clipboard,
        shortcuts_open,
        modal_open,
        unsaved_open: Signal::derive(move || pending_action.get().is_some()),
        push_snapshot: push_snapshot.clone(),
        do_undo: Rc::new(do_undo),
        do_redo: Rc::new(do_redo),
    };

    // Hide the welcome overlay on first user interaction (registered before hotkeys
    // so Ctrl+N finishes with the overlay visible again).
    {
        let show_welcome = doc.show_welcome;
        let _ = window_event_listener(leptos::ev::pointerdown, move |_| show_welcome.set(false));
        let _ = window_event_listener(leptos::ev::keydown, move |_| show_welcome.set(false));
        let _ = window_event_listener(leptos::ev::wheel, move |_| show_welcome.set(false));
    }

    register_hotkeys(ctx);

    let initialized = lifecycle::register_settings_and_startup(
        is_tauri,
        doc.clone(),
        request_action.clone(),
        settings,
        save_dir,
        tools_zone,
        shapes_zone,
        toolbar_zone,
        main_menu_open,
    );
    lifecycle::register_autosave(is_tauri, doc.clone(), settings);

    create_effect(move |_| {
        let is_arrow = matches!(selected_tool.get(), Tool::Arrow);
        default_line_style.update(|ls| ls.has_end_arrowhead = is_arrow);
    });

    // Close the chart data editor if its target chart was deleted or deselected.
    create_effect(move |_| {
        let sel = selected_ids.get();
        if let Some(edit_id) = chart_editing_id.get() {
            let exists = scene.with(|s| {
                s.with_element(edit_id, |el, _| matches!(el, Element::Chart(_)))
                    .unwrap_or(false)
            });
            if !exists || !sel.contains(&edit_id) {
                chart_editing_id.set(None);
            }
        }
    });

    // ── Panel visibility ───────────────────────────────────────────────────
    let show_panel = Signal::derive(move || {
        if read_mode_index.get().is_some() {
            return false;
        }
        let mode = canvas_mode.get();
        (mode == CanvasMode::Select && !selected_ids.get().is_empty()) || mode == CanvasMode::Draw
    });

    view! {
        <div class="w-screen h-screen bg-bg text-fg" data-theme=move || settings.get().theme.attr()>
            <Canvas
                inputs=crate::canvas::CanvasInputs {
                    selected_ids,
                    cursor_screen,
                    cursor_world,
                    viewport,
                    selected_tool,
                    canvas_mode,
                    scene,
                    settings,
                    hide_center: doc.show_welcome,
                    push_snapshot: push_snapshot.clone(),
                    discard_snapshot,
                    export_crop_active,
                    on_crop_export,
                    default_style,
                    default_line_style,
                    default_connector_variant,
                    default_chart_style,
                    default_frame_style,
                    chart_editing_id,
                    theme_open,
                    modal_open,
                    on_context_menu: on_canvas_menu,
                    pending_placement,
                }
                on_text_commit=on_text_commit
                shortcuts_open=shortcuts_open
            />
            <WelcomeOverlay welcome=doc.show_welcome generation=doc.generation />
            <ToolBar
                doc=doc.clone()
                request_action=request_action.clone()
                viewport=viewport
                canvas_mode=canvas_mode
                selected_tool=selected_tool
                on_undo=do_undo
                on_redo=do_redo
                can_undo=can_undo
                can_redo=can_redo
                export_crop_active=export_crop_active
                on_crop_export=on_crop_export
                shortcuts_open=shortcuts_open
                settings=settings
                image_import=image_import
                chart_import=chart_import.clone()
                zone=toolbar_zone
                active_drag=active_drag
                on_drop_snap=on_panel_zone_changed.clone()
            />
            <PanelSnapHighlight
                active_drag=active_drag.into()
                tools_zone=tools_zone.into()
                shapes_zone=shapes_zone.into()
                toolbar_zone=toolbar_zone.into()
            />
            <Dock
                selected_tool=selected_tool
                canvas_mode=canvas_mode
                zone=tools_zone
                shapes_zone=shapes_zone.into()
                toolbar_zone=toolbar_zone.into()
                active_drag=active_drag
                on_drop_snap=on_panel_zone_changed
            />
            <CanvasStatus scene=scene viewport=viewport />
            <MainMenuButton context=main_menu.clone() />
            <SettingsPanel
                settings=settings
                theme_open=theme_open
                catalogue=catalogue.clone()
                frames=frames.clone()
                request_action=request_action
            />
            <FrameReaderOverlay context=frames.clone() />
            <MainMenu context=main_menu.clone() />
            <ShortcutsModal shortcuts_open=shortcuts_open />
            <WhatsNewModal open=whats_new_open />
            <ThemePicker open=theme_open settings=settings />
            <UnsavedChangesDialog
                pending=pending_action
                on_save=dialog_save
                on_discard=dialog_discard
                on_cancel=dialog_cancel
            />
            <SaveSnippetDialog
                pending=catalogue.pending
                name=catalogue.pending_name
                on_local=snippet_local
                on_global=snippet_global
                on_cancel=snippet_cancel
            />
            <CatalogueContextMenu context=catalogue.clone() />
            <FramesContextMenu context=frames.clone() />
            <SelectionContextMenu
                context=catalogue
                chart_editing_id=chart_editing_id
                frames=frames
            />
            <ChartDataEditor
                scene=scene
                chart_editing_id=chart_editing_id
                viewport=viewport
                chart_import=chart_import
                push_snapshot=push_snapshot.clone()
            />
            <Toasts notifications=notifications />
            <DeleteUndoBanner context=main_menu />
            <OpeningScreen loaded=initialized.into() />

            <div
                node_ref=shapes_panel_ref
                class=move || shapes_container_class(shapes_zone.get(), tools_zone.get(), toolbar_zone.get())
                class:hidden=move || !show_panel.get()
            >
                <div class=move || {
                    let is_h = shapes_effective_zone.get().is_horizontal();
                    let layout = if is_h {
                        "flex flex-row items-center gap-2 p-1.5"
                    } else {
                        "flex flex-col p-2"
                    };
                    let anim = if is_shapes_dragging.get() {
                        ""
                    } else {
                        match shapes_effective_zone.get() {
                            PanelZone::Top | PanelZone::Bottom => "animate-panel-expand-y",
                            PanelZone::Left => "animate-panel-slide-left",
                            PanelZone::Right => "animate-panel-slide-right",
                        }
                    };
                    let transition = if is_shapes_dragging.get() { "" } else { "transition-all duration-200" };
                    format!("{} {} {} {}", styles::PANEL, layout, anim, transition)
                }>
                    <div
                        node_ref=shapes_grip_ref
                        class=move || {
                            if shapes_effective_zone.get().is_horizontal() {
                                "cursor-grab active:cursor-grabbing p-1.5 text-subtle/60 hover:text-fg select-none rounded flex items-center justify-center transition-colors group shrink-0"
                            } else {
                                "cursor-grab active:cursor-grabbing px-3 pt-2 pb-1 text-subtle/60 hover:text-fg select-none rounded-t-lg flex items-center justify-center transition-colors group shrink-0"
                            }
                        }
                        on:pointerdown=on_shapes_grip_pointerdown
                        title="Drag to move panel"
                    >
                        {move || {
                            if shapes_effective_zone.get().is_horizontal() {
                                grip_line_vertical().into_view()
                            } else {
                                grip_line_horizontal().into_view()
                            }
                        }}
                    </div>
                    <div class=move || if shapes_effective_zone.get().is_horizontal() { "px-1 flex items-center min-w-0" } else { "pb-2 px-3" }>
                        <StylingPanel context=StylingPanelContext {
                            scene,
                            selected_ids,
                            selected_tool,
                            default_style,
                            default_line_style,
                            default_connector_variant,
                            default_chart_style,
                            default_frame_style,
                            chart_editing_id,
                            viewport,
                            clipboard,
                            push_snapshot,
                            canvas_mode,
                            cursor_world,
                            settings,
                            on_save_snippet,
                            notifications: doc.notifications,
                            zone: shapes_effective_zone,
                        } />
                    </div>
                </div>
            </div>
        </div>
    }
}
