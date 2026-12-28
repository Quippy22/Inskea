use std::rc::Rc;

use crate::canvas::settings::CanvasSettings;
use crate::canvas::{Canvas, CanvasMode, CropExportCallback, PendingPlacement, Viewport};
use crate::document::{DocContext, PendingAction, RequestAction};
use crate::edit_ops::{Clipboard, CopiedStyle};
use crate::history::History;
use crate::hotkeys::{register_hotkeys, HotkeysContext};
use crate::lifecycle;
use crate::model::{Color, Element, ElementId, Point, Scene};
use crate::paste_drop;
use crate::tauri_bridge;
use crate::ui::chart_import::ChartImport;
use crate::ui::components::{StylingPanel, StylingPanelContext};
use crate::ui::dock::{Dock, Tool};
use crate::ui::image_import::ImageImport;
use crate::ui::notify::Toasts;
use crate::ui::styles;
use crate::ui::{
    file_ops, grip_line_horizontal, grip_line_vertical, shapes_container_class, CanvasFindBar,
    CanvasStatus, CatalogueContext, CatalogueContextMenu, CatalogueTab, ChartDataEditor,
    CommandPalette, CommandPaletteContext, DeleteUndoBanner, DraggedPanel, FrameReaderOverlay,
    FramesContext, FramesContextMenu, ImportDiagramModal, MainMenu, MainMenuButton,
    MainMenuContext, OpeningScreen, PanelDrag, PanelSnapHighlight, PanelZone, SaveSnippetDialog,
    SelectionContextMenu, SettingsPanel, ShortcutsModal, ThemePicker, ToolBar,
    UnsavedChangesDialog, UpdateController, WelcomeOverlay, WhatsNewModal,
};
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
    let command_palette_open = create_rw_signal(false);
    let find_open = create_rw_signal(false);
    let diagram_import_open = create_rw_signal(false);
    let browser_settings_open = create_rw_signal(false);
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
    let style_clipboard = create_rw_signal::<Option<CopiedStyle>>(None);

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

    let panel_zones =
        create_memo(move |_| settings.with(|s| (s.tools_zone, s.shapes_zone, s.toolbar_zone)));
    create_effect(move |_| {
        let (tz, sz, tb) = panel_zones.get();
        if tools_zone.get_untracked() != tz {
            tools_zone.set(tz);
        }
        if shapes_zone.get_untracked() != sz {
            shapes_zone.set(sz);
        }
        if toolbar_zone.get_untracked() != tb {
            toolbar_zone.set(tb);
        }
    });

    let shapes_drag = PanelDrag::new(
        DraggedPanel::Shapes,
        shapes_zone,
        active_drag,
        Some(on_panel_zone_changed.clone()),
    );
    let shapes_panel_ref = shapes_drag.panel_ref;
    let shapes_grip_ref = shapes_drag.grip_ref;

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
    let baseline = create_rw_signal(scene.with_untracked(crate::model::SceneBaseline::capture));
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
    let defaults = crate::canvas::DefaultStyles::with_stroke(Color::new(Color::WHITE));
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
        defaults,
        push_snapshot: push_snapshot.clone(),
    };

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
    let updater = UpdateController::new(notifications, request_action.clone());

    let modal_open = Signal::derive(move || {
        pending_action.with(Option::is_some)
            || theme_open.get()
            || snippet_open.with(Option::is_some)
            || read_mode_index.get().is_some()
            || whats_new_open.get()
            || main_menu_open.get()
            || browser_settings_open.get()
            || command_palette_open.get()
            || diagram_import_open.get()
    });

    paste_drop::register_file_drop(
        is_tauri,
        doc.clone(),
        image_import.clone(),
        chart_import.clone(),
        modal_open,
        shortcuts_open,
        push_snapshot.clone(),
    );
    paste_drop::register_paste(
        doc.clone(),
        image_import.clone(),
        chart_import.clone(),
        viewport,
        cursor_world,
        canvas_mode,
        defaults.element,
        clipboard,
        modal_open,
        shortcuts_open,
        push_snapshot.clone(),
    );

    {
        let catalogue_escape = catalogue.clone();
        let frames_escape = frames.clone();
        let main_menu_escape = main_menu.clone();
        let _ = window_event_listener(leptos::ev::keydown, move |ev: leptos::ev::KeyboardEvent| {
            if ev.key() != "Escape" {
                return;
            }
            if pending_action.with_untracked(Option::is_some) {
                ev.prevent_default();
                dialog_cancel.call(());
            } else if command_palette_open.get_untracked() {
                ev.prevent_default();
                command_palette_open.set(false);
            } else if find_open.get_untracked() {
                ev.prevent_default();
                find_open.set(false);
            } else if shortcuts_open.get_untracked() {
                ev.prevent_default();
                shortcuts_open.set(false);
            } else if whats_new_open.get_untracked() {
                ev.prevent_default();
                whats_new_open.set(false);
            } else if theme_open.get_untracked() {
                ev.prevent_default();
                theme_open.set(false);
            } else if main_menu_pending_delete.with_untracked(Option::is_some) {
                ev.prevent_default();
                main_menu_pending_delete.set(None);
            } else if main_menu_escape.dismiss_card_menu() {
                ev.prevent_default();
            } else if main_menu_settings_open.get_untracked() {
                ev.prevent_default();
                main_menu_settings_open.set(false);
            } else if browser_settings_open.get_untracked() {
                ev.prevent_default();
                browser_settings_open.set(false);
            } else if main_menu_open.get_untracked() {
                ev.prevent_default();
                main_menu_escape.close_menu();
            } else if catalogue_escape.pending.with_untracked(Option::is_some) {
                ev.prevent_default();
                catalogue_escape.cancel_save();
            } else if catalogue_escape.menu.with_untracked(Option::is_some) {
                ev.prevent_default();
                catalogue_escape.menu.set(None);
            } else if frames_escape.menu.with_untracked(Option::is_some) {
                ev.prevent_default();
                frames_escape.menu.set(None);
            } else if catalogue_escape
                .selection_menu
                .with_untracked(Option::is_some)
            {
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
        style_clipboard,
        defaults,
        cursor_world,
        viewport,
        shortcuts_open,
        command_palette_open,
        find_open,
        modal_open,
        unsaved_open: Signal::derive(move || pending_action.with(Option::is_some)),
        push_snapshot: push_snapshot.clone(),
        do_undo: Rc::new(do_undo),
        do_redo: Rc::new(do_redo),
    };

    // Hide the welcome overlay on first user interaction (registered before hotkeys
    // so Ctrl+N finishes with the overlay visible again).
    {
        let show_welcome = doc.show_welcome;
        let dismiss_welcome = move || {
            if show_welcome.get_untracked() {
                show_welcome.set(false);
            }
        };
        let _ = window_event_listener(leptos::ev::pointerdown, move |_| dismiss_welcome());
        let _ = window_event_listener(leptos::ev::keydown, move |_| dismiss_welcome());
        let _ = window_event_listener(leptos::ev::wheel, move |_| dismiss_welcome());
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
    lifecycle::register_autosave(is_tauri, doc.clone(), settings, initialized);

    create_effect(move |_| {
        let is_arrow = matches!(selected_tool.get(), Tool::Arrow);
        defaults.line.update(|ls| ls.has_end_arrowhead = is_arrow);
    });

    // Close the chart data editor if its target chart was deleted or deselected.
    create_effect(move |_| {
        let Some(edit_id) = chart_editing_id.get() else {
            return;
        };
        let still_selected = selected_ids.with(|sel| sel.contains(&edit_id));
        let exists = still_selected
            && scene.with(|s| {
                s.with_element(edit_id, |el, _| matches!(el, Element::Chart(_)))
                    .unwrap_or(false)
            });
        if !exists {
            chart_editing_id.set(None);
        }
    });

    // ── Panel visibility ───────────────────────────────────────────────────
    let show_panel = Signal::derive(move || {
        if read_mode_index.get().is_some() {
            return false;
        }
        let mode = canvas_mode.get();
        (mode == CanvasMode::Select && !selected_ids.with(Vec::is_empty))
            || mode == CanvasMode::Draw
    });

    let app_theme = create_memo(move |_| settings.with(|s| s.theme));

    view! {
        <div class="w-screen h-screen bg-bg text-fg" data-theme=move || app_theme.get().attr()>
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
                    defaults,
                    chart_editing_id,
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
                diagram_import_open=diagram_import_open
                default_style=defaults.element
                settings=settings
                image_import=image_import.clone()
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
            <CanvasStatus scene=scene viewport=viewport settings=settings />
            <MainMenuButton context=main_menu.clone() />
            <SettingsPanel
                settings=settings
                browser_settings_open=browser_settings_open
                theme_open=theme_open
                shortcuts_open=shortcuts_open
                whats_new_open=whats_new_open
                catalogue=catalogue.clone()
                frames=frames.clone()
                updater=updater.clone()
            />
            <FrameReaderOverlay context=frames.clone() />
            <MainMenu context=main_menu.clone() updater=updater />
            <CanvasFindBar
                open=find_open
                scene=scene
                selected_ids=selected_ids
                viewport=viewport
                canvas_mode=canvas_mode
            />
            <CommandPalette context=CommandPaletteContext {
                open: command_palette_open,
                doc: doc.clone(),
                style_clipboard,
                defaults,
                cursor_world,
                viewport,
                canvas_mode,
                selected_tool,
                settings,
                browser_settings_open,
                theme_open,
                find_open,
                diagram_import_open,
                shortcuts_open,
                whats_new_open,
                main_menu: main_menu.clone(),
                frames: frames.clone(),
                image_import: image_import.clone(),
                chart_import: chart_import.clone(),
                push_snapshot: push_snapshot.clone(),
                do_undo: Rc::new(do_undo),
                do_redo: Rc::new(do_redo),
            } />
            <ImportDiagramModal
                open=diagram_import_open
                doc=doc.clone()
                viewport=viewport
                canvas_mode=canvas_mode
                default_style=defaults.element
                image_import=image_import
                push_snapshot=push_snapshot.clone()
            />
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
                    let is_h = shapes_drag.effective_zone.get().is_horizontal();
                    let layout = if is_h {
                        "flex flex-row items-center gap-2 p-1.5"
                    } else {
                        "flex flex-col p-2"
                    };
                    let anim = if shapes_drag.is_dragging.get() {
                        ""
                    } else {
                        match shapes_drag.effective_zone.get() {
                            PanelZone::Top | PanelZone::Bottom => "animate-panel-expand-y",
                            PanelZone::Left => "animate-panel-slide-left",
                            PanelZone::Right => "animate-panel-slide-right",
                        }
                    };
                    let transition = if shapes_drag.is_dragging.get() { "" } else { "transition-all duration-200" };
                    format!("{} {} {} {}", styles::PANEL, layout, anim, transition)
                }>
                    <div
                        node_ref=shapes_grip_ref
                        class=move || {
                            if shapes_drag.effective_zone.get().is_horizontal() {
                                "cursor-grab active:cursor-grabbing p-1.5 text-subtle/60 hover:text-fg select-none rounded flex items-center justify-center transition-colors group shrink-0"
                            } else {
                                "cursor-grab active:cursor-grabbing px-3 pt-2 pb-1 text-subtle/60 hover:text-fg select-none rounded-t-lg flex items-center justify-center transition-colors group shrink-0"
                            }
                        }
                        on:pointerdown=move |ev| shapes_drag.on_grip_pointerdown(ev)
                        title="Drag to move panel"
                    >
                        {move || {
                            if shapes_drag.effective_zone.get().is_horizontal() {
                                grip_line_vertical().into_view()
                            } else {
                                grip_line_horizontal().into_view()
                            }
                        }}
                    </div>
                    <div class=move || if shapes_drag.effective_zone.get().is_horizontal() { "px-1 flex items-center min-w-0" } else { "pb-2 px-3" }>
                        <StylingPanel context=StylingPanelContext {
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
                            notifications: doc.notifications,
                            zone: shapes_drag.effective_zone,
                        } />
                    </div>
                </div>
            </div>
        </div>
    }
}
