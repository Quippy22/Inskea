use std::rc::Rc;

use leptos::ev;
use leptos::*;

use crate::canvas::settings::{CanvasSettings, GridStyle, Theme};
use crate::canvas::{CanvasMode, Viewport};
use crate::document::DocContext;
use crate::edit_ops;
use crate::model::{Alignment, Distribution, Element, ElementId};
use crate::tauri_bridge;
use crate::ui::chart_import::ChartImport;
use crate::ui::dock::Tool;
use crate::ui::export;
use crate::ui::file_ops;
use crate::ui::frames::FramesContext;
use crate::ui::icon;
use crate::ui::image_import::ImageImport;
use crate::ui::main_menu::MainMenuContext;
use crate::ui::notify;

#[derive(Clone)]
pub struct CommandPaletteContext {
    pub open: RwSignal<bool>,
    pub doc: DocContext,
    pub style_clipboard: RwSignal<Option<edit_ops::CopiedStyle>>,
    pub defaults: crate::canvas::DefaultStyles,
    pub cursor_world: RwSignal<crate::model::Point>,
    pub viewport: RwSignal<Viewport>,
    pub canvas_mode: RwSignal<CanvasMode>,
    pub selected_tool: RwSignal<Tool>,
    pub settings: RwSignal<CanvasSettings>,
    pub browser_settings_open: RwSignal<bool>,
    pub theme_open: RwSignal<bool>,
    pub find_open: RwSignal<bool>,
    pub diagram_import_open: RwSignal<bool>,
    pub shortcuts_open: RwSignal<bool>,
    pub whats_new_open: RwSignal<bool>,
    pub main_menu: MainMenuContext,
    pub frames: FramesContext,
    pub image_import: ImageImport,
    pub chart_import: ChartImport,
    pub push_snapshot: Rc<dyn Fn()>,
    pub do_undo: Rc<dyn Fn()>,
    pub do_redo: Rc<dyn Fn()>,
}

#[derive(Clone)]
struct PaletteCommand {
    id: String,
    category: &'static str,
    label: String,
    keywords: String,
    shortcut: Option<&'static str>,
    run: Rc<dyn Fn()>,
}

impl PartialEq for PaletteCommand {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.category == other.category
            && self.label == other.label
            && self.shortcut == other.shortcut
    }
}

fn matches_query(category: &str, label: &str, keywords: &str, query: &str) -> bool {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(str::to_lowercase)
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return true;
    }
    let cat = category.to_lowercase();
    let lbl = label.to_lowercase();
    let kw = keywords.to_lowercase();
    tokens
        .iter()
        .all(|t| lbl.contains(t) || cat.contains(t) || kw.contains(t))
}

fn focus_input(input_ref: NodeRef<leptos::html::Input>) {
    fn try_focus(input_ref: NodeRef<leptos::html::Input>, mut attempts: u32) {
        if let Some(el) = input_ref.get_untracked() {
            let _ = el.focus();
            el.select();
        } else if attempts < 10 {
            attempts += 1;
            leptos::leptos_dom::helpers::request_animation_frame(move || {
                try_focus(input_ref, attempts);
            });
        }
    }
    leptos::leptos_dom::helpers::request_animation_frame(move || try_focus(input_ref, 0));
}

fn window_size() -> crate::model::Point {
    let win = web_sys::window();
    let w = win
        .as_ref()
        .and_then(|w| w.inner_width().ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(1280.0);
    let h = win
        .and_then(|w| w.inner_height().ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(720.0);
    crate::model::Point::new(w, h)
}

fn build_commands(ctx: &CommandPaletteContext) -> Vec<PaletteCommand> {
    let mut cmds = Vec::new();
    let mut add = |id: &str,
                   category: &'static str,
                   label: String,
                   keywords: &str,
                   shortcut: Option<&'static str>,
                   run: Rc<dyn Fn()>| {
        cmds.push(PaletteCommand {
            id: id.to_string(),
            category,
            label,
            keywords: keywords.to_string(),
            shortcut,
            run,
        });
    };

    // ── Tools ────────────────────────────────────────────────────────────────
    for (id, label, tool, shortcut, kw) in [
        (
            "tool-rect",
            "Rectangle tool",
            Tool::Rectangle,
            Some("1"),
            "box square shape",
        ),
        (
            "tool-ellipse",
            "Ellipse tool",
            Tool::Ellipse,
            Some("2"),
            "circle oval shape",
        ),
        (
            "tool-line",
            "Line tool",
            Tool::Line,
            Some("3"),
            "segment connector",
        ),
        (
            "tool-arrow",
            "Arrow tool",
            Tool::Arrow,
            Some("4"),
            "connector pointer",
        ),
        (
            "tool-text",
            "Text tool",
            Tool::Text,
            Some("5"),
            "label typography",
        ),
        (
            "tool-freehand",
            "Freehand tool",
            Tool::Freehand,
            Some("F"),
            "draw sketch pen",
        ),
        (
            "tool-chart",
            "Chart tool",
            Tool::Chart,
            None,
            "bar line donut graph data",
        ),
        (
            "tool-frame",
            "Frame tool",
            Tool::Frame,
            None,
            "artboard slide page",
        ),
    ] {
        let selected_tool = ctx.selected_tool;
        let canvas_mode = ctx.canvas_mode;
        add(
            id,
            "Tools",
            label.to_string(),
            kw,
            shortcut,
            Rc::new(move || {
                selected_tool.set(tool);
                canvas_mode.set(CanvasMode::Draw);
            }),
        );
    }

    // ── Modes ────────────────────────────────────────────────────────────────
    for (id, label, mode, shortcut, kw) in [
        (
            "mode-select",
            "Select mode",
            CanvasMode::Select,
            Some("S"),
            "cursor pointer",
        ),
        (
            "mode-pan",
            "Pan / Hand mode",
            CanvasMode::Pan,
            Some("A"),
            "move camera scroll",
        ),
        (
            "mode-draw",
            "Draw mode",
            CanvasMode::Draw,
            Some("D"),
            "create",
        ),
        (
            "mode-erase",
            "Eraser mode",
            CanvasMode::Erase,
            Some("E"),
            "delete remove",
        ),
    ] {
        let canvas_mode = ctx.canvas_mode;
        add(
            id,
            "Modes",
            label.to_string(),
            kw,
            shortcut,
            Rc::new(move || canvas_mode.set(mode)),
        );
    }

    // ── Edit ─────────────────────────────────────────────────────────────────
    add(
        "edit-undo",
        "Edit",
        "Undo".to_string(),
        "history revert",
        Some("Ctrl+Z"),
        ctx.do_undo.clone(),
    );
    add(
        "edit-redo",
        "Edit",
        "Redo".to_string(),
        "history forward",
        Some("Ctrl+Shift+Z"),
        ctx.do_redo.clone(),
    );
    {
        let doc = ctx.doc.clone();
        let style_clipboard = ctx.style_clipboard;
        let defaults = ctx.defaults;
        let cursor_world = ctx.cursor_world;
        add(
            "edit-copy-style",
            "Edit",
            "Copy style (Eyedropper)".to_string(),
            "pipette sample color stroke fill",
            Some("Alt+C"),
            Rc::new(move || {
                if edit_ops::copy_style(
                    doc.scene,
                    doc.selected_ids,
                    cursor_world.get_untracked(),
                    style_clipboard,
                    Some(defaults),
                ) {
                    notify::info(doc.notifications, "Copied style");
                }
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let style_clipboard = ctx.style_clipboard;
        let snap = ctx.push_snapshot.clone();
        add(
            "edit-paste-style",
            "Edit",
            "Paste style to selection".to_string(),
            "apply color stroke fill brush",
            Some("Alt+V"),
            Rc::new(move || {
                if edit_ops::paste_style(doc.scene, doc.selected_ids, style_clipboard, &snap) {
                    notify::info(doc.notifications, "Pasted style");
                }
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let snap = ctx.push_snapshot.clone();
        add(
            "edit-dup",
            "Edit",
            "Duplicate selection".to_string(),
            "clone copy",
            Some("Ctrl+D"),
            Rc::new(move || {
                if edit_ops::duplicate_selection(doc.scene, doc.selected_ids, &snap) {
                    notify::info(doc.notifications, "Duplicated elements");
                }
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let cursor_world = ctx.cursor_world;
        let snap = ctx.push_snapshot.clone();
        add(
            "edit-lock",
            "Edit",
            "Lock / unlock selection".to_string(),
            "freeze background protect",
            Some("Ctrl+L"),
            Rc::new(move || {
                if let Some(msg) = edit_ops::toggle_lock_selection(
                    doc.scene,
                    doc.selected_ids,
                    cursor_world.get_untracked(),
                    &snap,
                ) {
                    notify::info(doc.notifications, msg);
                }
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let snap = ctx.push_snapshot.clone();
        add(
            "edit-unlock-all",
            "Edit",
            "Unlock all elements".to_string(),
            "unfreeze release",
            Some("Ctrl+Shift+L"),
            Rc::new(move || {
                let count = edit_ops::unlock_all(doc.scene, &snap);
                if count > 0 {
                    notify::info(doc.notifications, format!("Unlocked {count} elements"));
                }
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let snap = ctx.push_snapshot.clone();
        add(
            "edit-group",
            "Edit",
            "Group selection".to_string(),
            "combine",
            Some("Ctrl+G"),
            Rc::new(move || {
                if edit_ops::group_selection(doc.scene, doc.selected_ids, &snap) {
                    notify::info(doc.notifications, "Grouped elements");
                }
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let snap = ctx.push_snapshot.clone();
        add(
            "edit-ungroup",
            "Edit",
            "Ungroup selection".to_string(),
            "split",
            Some("Ctrl+Shift+G"),
            Rc::new(move || {
                if edit_ops::ungroup_selection(doc.scene, doc.selected_ids, &snap) {
                    notify::info(doc.notifications, "Ungrouped elements");
                }
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let snap = ctx.push_snapshot.clone();
        add(
            "edit-flip-h",
            "Arrange",
            "Flip horizontal".to_string(),
            "mirror reflect reverse",
            Some("Shift+H"),
            Rc::new(move || {
                if edit_ops::flip_selection(
                    doc.scene,
                    doc.selected_ids,
                    edit_ops::FlipAxis::Horizontal,
                    &snap,
                ) {
                    notify::info(doc.notifications, "Flipped horizontally");
                }
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let snap = ctx.push_snapshot.clone();
        add(
            "edit-flip-v",
            "Arrange",
            "Flip vertical".to_string(),
            "mirror reflect invert",
            Some("Shift+V"),
            Rc::new(move || {
                if edit_ops::flip_selection(
                    doc.scene,
                    doc.selected_ids,
                    edit_ops::FlipAxis::Vertical,
                    &snap,
                ) {
                    notify::info(doc.notifications, "Flipped vertically");
                }
            }),
        );
    }
    for (id, label, alignment, msg) in [
        ("align-left", "Align left", Alignment::Left, "Aligned left"),
        (
            "align-center",
            "Align center horizontally",
            Alignment::HorizontalCenter,
            "Aligned center",
        ),
        (
            "align-right",
            "Align right",
            Alignment::Right,
            "Aligned right",
        ),
        ("align-top", "Align top", Alignment::Top, "Aligned top"),
        (
            "align-middle",
            "Align middle vertically",
            Alignment::VerticalCenter,
            "Aligned middle",
        ),
        (
            "align-bottom",
            "Align bottom",
            Alignment::Bottom,
            "Aligned bottom",
        ),
    ] {
        let doc = ctx.doc.clone();
        let snap = ctx.push_snapshot.clone();
        add(
            id,
            "Arrange",
            label.to_string(),
            "layout position",
            None,
            Rc::new(move || {
                if edit_ops::align_selection(doc.scene, doc.selected_ids, alignment, &snap) {
                    notify::info(doc.notifications, msg);
                }
            }),
        );
    }
    for (id, label, dist, msg) in [
        (
            "dist-h",
            "Distribute horizontally",
            Distribution::Horizontal,
            "Distributed horizontally",
        ),
        (
            "dist-v",
            "Distribute vertically",
            Distribution::Vertical,
            "Distributed vertically",
        ),
    ] {
        let doc = ctx.doc.clone();
        let snap = ctx.push_snapshot.clone();
        add(
            id,
            "Arrange",
            label.to_string(),
            "spacing even",
            None,
            Rc::new(move || {
                if edit_ops::distribute_selection(doc.scene, doc.selected_ids, dist, &snap) {
                    notify::info(doc.notifications, msg);
                }
            }),
        );
    }

    // ── File & Export ────────────────────────────────────────────────────────
    {
        let main_menu = ctx.main_menu.clone();
        add(
            "file-new",
            "File",
            "New drawing".to_string(),
            "blank canvas reset",
            Some("Ctrl+N"),
            Rc::new(move || main_menu.create_new_canvas()),
        );
    }
    {
        let main_menu = ctx.main_menu.clone();
        add(
            "file-open",
            "File",
            "Open drawing…".to_string(),
            "load skea",
            Some("Ctrl+O"),
            Rc::new(move || main_menu.open_file_dialog()),
        );
    }
    {
        let doc = ctx.doc.clone();
        add(
            "file-save",
            "File",
            "Save drawing".to_string(),
            "write skea",
            Some("Ctrl+S"),
            Rc::new(move || file_ops::file_save(doc.clone())),
        );
    }
    {
        let doc = ctx.doc.clone();
        add(
            "file-save-as",
            "File",
            "Save drawing as…".to_string(),
            "export skea",
            Some("Ctrl+Shift+S"),
            Rc::new(move || file_ops::file_save_as(doc.clone())),
        );
    }
    {
        let image_import = ctx.image_import.clone();
        add(
            "file-import-image",
            "File",
            "Import image…".to_string(),
            "png jpg svg picture",
            None,
            Rc::new(move || image_import.pick()),
        );
    }
    {
        let chart_import = ctx.chart_import.clone();
        add(
            "file-import-chart",
            "File",
            "Import chart data (CSV/JSON)…".to_string(),
            "table spreadsheet",
            None,
            Rc::new(move || chart_import.pick_csv()),
        );
    }
    {
        let diagram_import_open = ctx.diagram_import_open;
        add(
            "file-import-diagram",
            "File",
            "Import Mermaid / Markdown diagram…".to_string(),
            "flowchart outline graph text",
            None,
            Rc::new(move || diagram_import_open.set(true)),
        );
    }
    {
        let doc = ctx.doc.clone();
        let viewport = ctx.viewport;
        let canvas_mode = ctx.canvas_mode;
        let default_style = ctx.defaults.element;
        let image_import = ctx.image_import.clone();
        let push_snapshot = ctx.push_snapshot.clone();
        add(
            "file-import-svg",
            "File",
            "Import SVG (Vector)…".to_string(),
            "vector graphics shapes",
            None,
            Rc::new(move || {
                crate::ui::diagram_import::pick_svg_file(
                    doc.clone(),
                    viewport,
                    canvas_mode,
                    default_style,
                    image_import.clone(),
                    push_snapshot.clone(),
                );
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let settings = ctx.settings;
        let viewport = ctx.viewport;
        add(
            "export-copy-png",
            "Export",
            "Copy selection as PNG".to_string(),
            "clipboard image raster",
            None,
            Rc::new(move || {
                let bg = settings.with_untracked(|s| s.theme);
                let vp = viewport.get_untracked();
                let selected = doc.selected_ids.get_untracked();
                doc.scene.with_untracked(|s| {
                    export::copy_selection_png(
                        s,
                        &vp,
                        window_size(),
                        &selected,
                        bg,
                        doc.notifications,
                    );
                });
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let settings = ctx.settings;
        let viewport = ctx.viewport;
        add(
            "export-copy-svg",
            "Export",
            "Copy selection as SVG".to_string(),
            "clipboard vector markup",
            None,
            Rc::new(move || {
                let bg = settings.with_untracked(|s| s.theme);
                let vp = viewport.get_untracked();
                let selected = doc.selected_ids.get_untracked();
                doc.scene.with_untracked(|s| {
                    export::copy_selection_svg(
                        s,
                        &vp,
                        window_size(),
                        &selected,
                        bg,
                        doc.notifications,
                    );
                });
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let settings = ctx.settings;
        let viewport = ctx.viewport;
        add(
            "export-png",
            "Export",
            "Export canvas as PNG".to_string(),
            "raster image",
            None,
            Rc::new(move || {
                let bg = settings.with_untracked(|s| s.theme);
                let vp = viewport.get_untracked();
                let stem =
                    export::document_stem(doc.saved_path.get_untracked().as_deref(), "canvas");
                let svg = doc
                    .scene
                    .with_untracked(|s| export::scene_to_svg(s, &vp, window_size(), None, bg));
                export::deliver_png(svg, format!("{stem}.png"), doc.notifications);
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let settings = ctx.settings;
        let viewport = ctx.viewport;
        add(
            "export-svg",
            "Export",
            "Export canvas as SVG".to_string(),
            "vector",
            None,
            Rc::new(move || {
                let bg = settings.with_untracked(|s| s.theme);
                let vp = viewport.get_untracked();
                let stem =
                    export::document_stem(doc.saved_path.get_untracked().as_deref(), "canvas");
                let svg = doc
                    .scene
                    .with_untracked(|s| export::scene_to_svg(s, &vp, window_size(), None, bg));
                export::deliver_svg(svg, format!("{stem}.svg"), doc.notifications);
            }),
        );
    }
    {
        let doc = ctx.doc.clone();
        let settings = ctx.settings;
        add(
            "export-pdf",
            "Export",
            "Export all frames as PDF".to_string(),
            "document slides print",
            None,
            Rc::new(move || {
                let bg = settings.with_untracked(|s| s.theme);
                doc.scene.with_untracked(|s| {
                    export::export_all_frames_pdf(s, bg, doc.notifications);
                });
            }),
        );
    }

    // ── View & Settings ──────────────────────────────────────────────────────
    {
        let viewport = ctx.viewport;
        let doc = ctx.doc.clone();
        add(
            "view-zoom-fit",
            "View",
            "Zoom to fit all".to_string(),
            "camera frame overview bounds",
            Some("Shift+1"),
            Rc::new(move || {
                let screen = window_size();
                let mut fitted = false;
                doc.scene.with_untracked(|s| {
                    viewport.update(|vp| {
                        fitted = vp.zoom_to_fit(s, screen);
                    });
                });
                if !fitted {
                    notify::info(doc.notifications, "Canvas is empty");
                }
            }),
        );
    }
    {
        let viewport = ctx.viewport;
        let doc = ctx.doc.clone();
        add(
            "view-zoom-selection",
            "View",
            "Zoom to selection".to_string(),
            "camera focus selected bounds",
            Some("Shift+2"),
            Rc::new(move || {
                let screen = window_size();
                let ids = doc.selected_ids.get_untracked();
                let mut fitted = false;
                doc.scene.with_untracked(|s| {
                    viewport.update(|vp| {
                        fitted = vp.zoom_to_selection(s, &ids, screen);
                    });
                });
                if !fitted {
                    notify::info(doc.notifications, "Select elements to zoom to selection");
                }
            }),
        );
    }
    {
        let viewport = ctx.viewport;
        add(
            "view-reset-zoom",
            "View",
            "Reset zoom to 100%".to_string(),
            "camera scale",
            Some("Shift+0"),
            Rc::new(move || {
                viewport.update(|vp| vp.zoom = 1.0);
            }),
        );
    }
    {
        let settings = ctx.settings;
        let notifications = ctx.doc.notifications;
        add(
            "view-toggle-minimap",
            "View",
            "Toggle minimap".to_string(),
            "overview radar navigator corner",
            None,
            Rc::new(move || {
                let mut enabled = false;
                settings.update(|s| {
                    s.show_minimap = !s.show_minimap;
                    enabled = s.show_minimap;
                });
                notify::info(
                    notifications,
                    if enabled {
                        "Minimap enabled"
                    } else {
                        "Minimap hidden"
                    },
                );
            }),
        );
    }
    {
        let settings = ctx.settings;
        let notifications = ctx.doc.notifications;
        add(
            "view-cycle-grid",
            "View",
            "Cycle grid style (Dot / Line / Off)".to_string(),
            "background canvas",
            None,
            Rc::new(move || {
                let mut next_label = "";
                settings.update(|s| {
                    s.grid_style = match s.grid_style {
                        GridStyle::Dot => {
                            next_label = "Grid: Line";
                            GridStyle::Line
                        }
                        GridStyle::Line => {
                            next_label = "Grid: Off";
                            GridStyle::Off
                        }
                        GridStyle::Off => {
                            next_label = "Grid: Dot";
                            GridStyle::Dot
                        }
                    };
                });
                notify::info(notifications, next_label);
            }),
        );
    }
    {
        let main_menu = ctx.main_menu.clone();
        let browser_settings_open = ctx.browser_settings_open;
        add(
            "settings-open",
            "Settings",
            "Open Settings".to_string(),
            "preferences config options grid theme",
            None,
            Rc::new(move || {
                if tauri_bridge::is_tauri() {
                    main_menu.open.set(true);
                    main_menu.settings_open.set(true);
                } else {
                    browser_settings_open.set(true);
                }
            }),
        );
    }
    {
        let settings = ctx.settings;
        let notifications = ctx.doc.notifications;
        add(
            "settings-autosave",
            "Settings",
            "Toggle autosave".to_string(),
            "save automatic",
            None,
            Rc::new(move || {
                let mut enabled = false;
                settings.update(|s| {
                    s.autosave = !s.autosave;
                    enabled = s.autosave;
                });
                notify::info(
                    notifications,
                    if enabled {
                        "Autosave enabled"
                    } else {
                        "Autosave disabled"
                    },
                );
            }),
        );
    }
    {
        let theme_open = ctx.theme_open;
        add(
            "view-themes",
            "Theme",
            "Open theme picker".to_string(),
            "color dark light appearance",
            None,
            Rc::new(move || theme_open.set(true)),
        );
    }
    for theme in Theme::ALL {
        let settings = ctx.settings;
        let notifications = ctx.doc.notifications;
        add(
            &format!("theme-{}", theme.attr()),
            "Theme",
            format!("Switch theme to {}", theme.label()),
            "color palette appearance",
            None,
            Rc::new(move || {
                settings.update(|s| s.theme = theme);
                notify::info(notifications, format!("Theme: {}", theme.label()));
            }),
        );
    }
    {
        let shortcuts_open = ctx.shortcuts_open;
        add(
            "help-shortcuts",
            "Help",
            "Keyboard shortcuts".to_string(),
            "hotkeys keys reference",
            Some("?"),
            Rc::new(move || shortcuts_open.set(true)),
        );
    }
    {
        let whats_new_open = ctx.whats_new_open;
        add(
            "help-whats-new",
            "Help",
            "What's new in Inskea".to_string(),
            "changelog release notes",
            None,
            Rc::new(move || whats_new_open.set(true)),
        );
    }
    {
        let find_open = ctx.find_open;
        add(
            "nav-find-text",
            "Navigation",
            "Find text on canvas".to_string(),
            "search label locate",
            Some("Ctrl+F"),
            Rc::new(move || find_open.set(true)),
        );
    }
    if tauri_bridge::is_tauri() {
        let main_menu = ctx.main_menu.clone();
        add(
            "nav-main-menu",
            "Navigation",
            "Toggle Main Menu".to_string(),
            "home boards library",
            Some("Ctrl+H"),
            Rc::new(move || {
                if main_menu.open.get_untracked() {
                    main_menu.close_menu();
                } else {
                    main_menu.settings_open.set(false);
                    main_menu.open.set(true);
                }
            }),
        );
    }

    // ── Dynamic Frames ───────────────────────────────────────────────────────
    let frame_entries: Vec<(ElementId, String)> = ctx.doc.scene.with_untracked(|scene| {
        scene
            .elements()
            .into_iter()
            .filter_map(|el| match el {
                Element::Frame(frame) => {
                    let title = if frame.name.trim().is_empty() {
                        format!("Frame {}", frame.frame_order + 1)
                    } else {
                        frame.name.clone()
                    };
                    Some((frame.data.id, title))
                }
                _ => None,
            })
            .collect()
    });
    for (fid, title) in frame_entries {
        let frames = ctx.frames.clone();
        add(
            &format!("frame-{fid}"),
            "Frames",
            format!("Jump to frame: {title}"),
            "artboard focus navigate",
            None,
            Rc::new(move || frames.select_and_focus(fid)),
        );
    }

    cmds
}

#[component]
pub fn CommandPalette(context: CommandPaletteContext) -> impl IntoView {
    let query = create_rw_signal(String::new());
    let active_idx = create_rw_signal(0usize);
    let input_ref = create_node_ref::<leptos::html::Input>();
    let commands = create_rw_signal(Vec::<PaletteCommand>::new());

    let ctx_for_open = context.clone();
    create_effect(move |_| {
        if ctx_for_open.open.get() {
            query.set(String::new());
            active_idx.set(0);
            commands.set(build_commands(&ctx_for_open));
            focus_input(input_ref);
        }
    });

    let filtered = create_memo(move |_| {
        let q = query.get();
        commands.with(|all| {
            all.iter()
                .filter(|cmd| matches_query(cmd.category, &cmd.label, &cmd.keywords, &q))
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    create_effect(move |_| {
        let len = filtered.with(Vec::len);
        if len == 0 || active_idx.get_untracked() >= len {
            active_idx.set(0);
        }
    });

    let open = context.open;
    let run_selected = move || {
        let idx = active_idx.get_untracked();
        let cmd = filtered.with_untracked(|list| list.get(idx).cloned());
        if let Some(cmd) = cmd {
            open.set(false);
            (cmd.run)();
        }
    };

    let on_keydown = move |ev: ev::KeyboardEvent| match ev.key().as_str() {
        "ArrowDown" => {
            ev.prevent_default();
            let len = filtered.with_untracked(Vec::len);
            if len > 0 {
                active_idx.update(|i| *i = (*i + 1) % len);
            }
        }
        "ArrowUp" => {
            ev.prevent_default();
            let len = filtered.with_untracked(Vec::len);
            if len > 0 {
                active_idx.update(|i| *i = if *i == 0 { len - 1 } else { *i - 1 });
            }
        }
        "Enter" => {
            ev.prevent_default();
            run_selected();
        }
        "Escape" => {
            ev.prevent_default();
            open.set(false);
        }
        _ => {}
    };

    view! {
        <Show when=move || open.get()>
            <div
                class="fixed inset-0 z-[75] flex items-start justify-center pt-[14vh] px-4 bg-black/45 backdrop-blur-[2px] animate-backdrop-in"
                on:pointerdown=move |_| open.set(false)
            >
                <div
                    class="w-full max-w-lg max-h-[65vh] flex flex-col rounded-xl bg-panel/95 backdrop-blur-md border border-border shadow-2xl overflow-hidden select-none animate-section-in"
                    role="dialog"
                    aria-modal="true"
                    aria-label="Command palette"
                    on:pointerdown=move |ev| ev.stop_propagation()
                    on:keydown=on_keydown
                >
                    <div class="flex items-center gap-2.5 px-3.5 py-2.5 border-b border-border/70">
                        <span class="text-subtle shrink-0">{icon::search_small()}</span>
                        <input
                            node_ref=input_ref
                            type="text"
                            placeholder="Type a command or search frames…"
                            aria-label="Search commands"
                            class="w-full bg-transparent text-sm text-fg placeholder:text-subtle/70 focus:outline-none"
                            prop:value=move || query.get()
                            on:input=move |ev| {
                                query.set(event_target_value(&ev));
                                active_idx.set(0);
                            }
                        />
                        <kbd class="px-1.5 py-0.5 text-[10px] font-mono text-subtle bg-surface/80 border border-border rounded shrink-0">
                            "Esc"
                        </kbd>
                    </div>

                    <div class="overflow-y-auto p-1.5 flex-1">
                        {move || {
                            let list = filtered.get();
                            if list.is_empty() {
                                return view! {
                                    <div class="py-8 text-center text-xs text-subtle">
                                        "No matching commands"
                                    </div>
                                }
                                .into_view();
                            }
                            let current = active_idx.get();
                            list.into_iter()
                                .enumerate()
                                .map(|(idx, cmd)| {
                                    let is_active = idx == current;
                                    let row_class = if is_active {
                                        "w-full flex items-center justify-between gap-3 px-3 py-2 rounded-lg text-left bg-accent/15 text-fg transition-colors cursor-pointer"
                                    } else {
                                        "w-full flex items-center justify-between gap-3 px-3 py-2 rounded-lg text-left text-fg hover:bg-surface/60 transition-colors cursor-pointer"
                                    };
                                    let run = cmd.run.clone();
                                    view! {
                                        <button
                                            type="button"
                                            class=row_class
                                            on:pointerenter=move |_| active_idx.set(idx)
                                            on:click=move |_| {
                                                open.set(false);
                                                (run)();
                                            }
                                        >
                                            <div class="flex items-center gap-2 min-w-0">
                                                <span class="text-[10px] uppercase tracking-wider text-subtle w-16 shrink-0">
                                                    {cmd.category}
                                                </span>
                                                <span class="text-xs truncate">{cmd.label}</span>
                                            </div>
                                            {cmd.shortcut.map(|sc| {
                                                view! {
                                                    <kbd class="px-1.5 py-0.5 text-[10px] font-mono text-subtle bg-surface/70 border border-border/80 rounded shrink-0">
                                                        {sc}
                                                    </kbd>
                                                }
                                            })}
                                        </button>
                                    }
                                    .into_view()
                                })
                                .collect_view()
                        }}
                    </div>
                </div>
            </div>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::matches_query;

    #[test]
    fn command_palette_matches_multi_token_queries_across_category_label_and_keywords() {
        assert!(matches_query("Tools", "Rectangle tool", "box square", ""));
        assert!(matches_query(
            "Tools",
            "Rectangle tool",
            "box square",
            "rect"
        ));
        assert!(matches_query(
            "Tools",
            "Rectangle tool",
            "box square",
            "tool box"
        ));
        assert!(matches_query(
            "Export",
            "Export all frames as PDF",
            "document slides",
            "pdf slides"
        ));
        assert!(!matches_query(
            "Tools",
            "Rectangle tool",
            "box square",
            "ellipse"
        ));
    }
}
