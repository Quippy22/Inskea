use crate::canvas::{CanvasMode, DefaultStyles, Viewport};
use crate::document::DocContext;
use crate::edit_ops::{self, Clipboard, CopiedStyle};
use crate::model::{Alignment, Distribution, Point};
use crate::tauri_bridge;
use crate::ui::dock::Tool;
use crate::ui::{notify, MainMenuContext};
use leptos::ev;
use leptos::*;
use std::rc::Rc;
use wasm_bindgen::JsCast;

pub(crate) const MODE_SHORTCUTS: &[(&str, &str)] = &[
    ("s", "Select mode"),
    ("a", "Pan mode"),
    ("d", "Draw mode"),
    ("e", "Erase mode"),
    ("Esc", "Cancel / pan mode"),
    ("Delete", "Delete selection"),
    ("Shift + drag", "Smart guides"),
    ("Alt + drag", "Quick clone / snap to grid"),
    ("?", "Keyboard shortcuts"),
    ("Ctrl+K", "Command palette"),
    ("Ctrl+F", "Find text on canvas"),
    ("Shift+1 / Shift+2", "Zoom to fit / selection"),
    ("Shift+0", "Reset zoom to 100%"),
];

pub(crate) const TOOL_SHORTCUTS: &[(&str, &str)] = &[
    ("1", "Rectangle"),
    ("2", "Ellipse"),
    ("3", "Line"),
    ("4", "Arrow"),
    ("5", "Text"),
    ("f", "Freehand"),
];

pub(crate) const EDIT_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+C", "Copy"),
    ("Ctrl+V", "Paste"),
    ("Alt+C / Alt+V", "Copy / paste style"),
    ("i", "Style eyedropper (sample / apply)"),
    ("Ctrl+D", "Duplicate"),
    ("Ctrl+T", "Add or edit element text"),
    ("Ctrl+G", "Group"),
    ("Ctrl+Shift+G", "Ungroup"),
    ("Ctrl+L", "Lock / unlock selection"),
    ("Ctrl+Shift+L", "Unlock all elements"),
    ("Shift+H / Shift+V", "Flip horizontal / vertical"),
    ("Ctrl+Alt+←/→/↑/↓", "Align selection"),
    ("Ctrl+Alt+Shift+←/↑", "Distribute selection"),
];

pub(crate) const FILE_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+Z", "Undo"),
    ("Ctrl+Shift+Z", "Redo"),
    ("Ctrl+S", "Save"),
    ("Ctrl+Shift+S", "Save As"),
    ("Ctrl+O", "Open"),
    ("Ctrl+N", "New document"),
];

pub(crate) const MAIN_MENU_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+H", "Toggle main menu"),
    ("Ctrl+F / /", "Search canvases"),
    ("P", "Toggle pinned filter"),
    ("↑ ↓ ← →", "Navigate cards"),
    ("Enter", "Open selected"),
    ("F2 / Del", "Rename / delete selected"),
    ("Ctrl+1 / 2 / 3", "Quick-open top 3"),
];

pub struct HotkeysContext {
    pub canvas_mode: RwSignal<CanvasMode>,
    pub selected_tool: RwSignal<Tool>,
    pub doc: DocContext,
    pub main_menu: MainMenuContext,
    pub clipboard: RwSignal<Clipboard>,
    pub style_clipboard: RwSignal<Option<CopiedStyle>>,
    pub defaults: DefaultStyles,
    pub cursor_world: RwSignal<Point>,
    pub viewport: RwSignal<Viewport>,
    pub shortcuts_open: RwSignal<bool>,
    pub command_palette_open: RwSignal<bool>,
    pub find_open: RwSignal<bool>,
    /// A blocking dialog is open; canvas shortcuts stay quiet.
    pub modal_open: Signal<bool>,
    /// Whether the unsaved-changes confirmation dialog is currently open.
    pub unsaved_open: Signal<bool>,
    pub push_snapshot: Rc<dyn Fn()>,
    pub do_undo: Rc<dyn Fn()>,
    pub do_redo: Rc<dyn Fn()>,
}

const TAB_TOOLS: [Tool; 5] = [
    Tool::Rectangle,
    Tool::Ellipse,
    Tool::Line,
    Tool::Arrow,
    Tool::Text,
];

fn next_tab_tool(current: Tool) -> Option<Tool> {
    let index = TAB_TOOLS.iter().position(|tool| *tool == current)?;
    Some(TAB_TOOLS[(index + 1) % TAB_TOOLS.len()])
}

/// Browser defaults that would fire alongside an app shortcut (Save Page,
/// Open File, New Window, bookmark, find-next, clipboard). Desktop-only
/// shortcuts (`Ctrl+H`, `Ctrl+1/2/3`) are only claimed under Tauri so browser
/// tab switching and history remain untouched.
fn is_browser_shortcut(key: &str, ctrl: bool, alt: bool, is_tauri: bool) -> bool {
    if ctrl {
        let common = matches!(
            key,
            "z" | "Z"
                | "s"
                | "S"
                | "d"
                | "D"
                | "g"
                | "G"
                | "n"
                | "N"
                | "o"
                | "O"
                | "c"
                | "C"
                | "t"
                | "T"
                | "k"
                | "K"
                | "f"
                | "F"
                | "l"
                | "L"
        );
        let desktop_only = is_tauri && matches!(key, "h" | "H" | "1" | "2" | "3");
        let align = alt && matches!(key, "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown");
        return common || desktop_only || align;
    }
    matches!(key, "Delete" | "Backspace")
}

pub(crate) fn is_text_input(target: &web_sys::EventTarget) -> bool {
    let node = target.clone().dyn_into::<web_sys::Node>();
    if let Ok(node) = node {
        if let Some(el) = node.dyn_ref::<web_sys::HtmlElement>() {
            let tag = el.tag_name();
            if tag.eq_ignore_ascii_case("input") || tag.eq_ignore_ascii_case("textarea") {
                return true;
            }
            if el.is_content_editable()
                || el.get_attribute("contenteditable").as_deref() == Some("true")
            {
                return true;
            }
        }
    }
    false
}

pub(crate) fn is_button_target(target: &web_sys::EventTarget) -> bool {
    target
        .clone()
        .dyn_into::<web_sys::HtmlElement>()
        .ok()
        .is_some_and(|el| el.tag_name().eq_ignore_ascii_case("button"))
}

pub fn register_hotkeys(ctx: HotkeysContext) {
    let is_tauri = tauri_bridge::is_tauri();
    let main_menu_open = ctx.main_menu.open;
    let main_menu = ctx.main_menu.clone();
    let shortcuts_open = ctx.shortcuts_open;
    let command_palette_open = ctx.command_palette_open;
    let find_open = ctx.find_open;
    let modal_open = ctx.modal_open;
    let unsaved_open = ctx.unsaved_open;
    let canvas_mode = ctx.canvas_mode;
    let selected_tool = ctx.selected_tool;

    let handle_menu_shortcut = {
        let menu = main_menu.clone();
        move |key: &str, ctrl: bool, in_input: bool, on_button: bool| -> bool {
            if ctrl && matches!(key, "f" | "F") {
                menu.focus_search();
                return true;
            }
            if in_input
                || menu.has_blocking_sub_overlay()
                || menu.theme_open.get_untracked()
                || menu.whats_new_open.get_untracked()
            {
                return false;
            }
            match (ctrl, key) {
                (false, "/") => {
                    menu.focus_search();
                    true
                }
                (false, "p") | (false, "P") => {
                    menu.pinned_only.update(|v| *v = !*v);
                    true
                }
                (false, "ArrowLeft") => {
                    menu.navigate_grid(-1, 0);
                    true
                }
                (false, "ArrowRight") => {
                    menu.navigate_grid(1, 0);
                    true
                }
                (false, "ArrowUp") => {
                    menu.navigate_grid(0, -1);
                    true
                }
                (false, "ArrowDown") => {
                    menu.navigate_grid(0, 1);
                    true
                }
                (false, "Enter") if !on_button => {
                    menu.open_selected();
                    true
                }
                (false, "F2") => {
                    menu.rename_selected();
                    true
                }
                (false, "Delete") | (false, "Backspace") => {
                    menu.delete_selected();
                    true
                }
                _ => false,
            }
        }
    };

    let handle_shortcut = move |key: &str, ctrl: bool, shift: bool, alt: bool| {
        match (ctrl, key) {
            (true, "z") | (true, "Z") => {
                if shift {
                    (ctx.do_redo)();
                } else {
                    (ctx.do_undo)();
                }
            }
            (false, "s") => ctx.canvas_mode.set(CanvasMode::Select),
            (false, "a") => ctx.canvas_mode.set(CanvasMode::Pan),
            (true, "d") | (true, "D") => {
                if edit_ops::duplicate_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Duplicated elements");
                }
            }
            (true, "g") | (true, "G") => {
                if shift {
                    if edit_ops::ungroup_selection(
                        ctx.doc.scene,
                        ctx.doc.selected_ids,
                        &ctx.push_snapshot,
                    ) {
                        notify::info(ctx.doc.notifications, "Ungrouped elements");
                    }
                } else if edit_ops::group_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Grouped elements");
                }
            }
            (true, "ArrowLeft") if alt && shift => {
                if edit_ops::distribute_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    Distribution::Horizontal,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Distributed horizontally");
                }
            }
            (true, "ArrowUp") if alt && shift => {
                if edit_ops::distribute_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    Distribution::Vertical,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Distributed vertically");
                }
            }
            (true, "ArrowLeft") if alt => {
                if edit_ops::align_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    Alignment::Left,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Aligned left");
                }
            }
            (true, "ArrowRight") if alt => {
                if edit_ops::align_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    Alignment::Right,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Aligned right");
                }
            }
            (true, "ArrowUp") if alt => {
                if edit_ops::align_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    Alignment::Top,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Aligned top");
                }
            }
            (true, "ArrowDown") if alt => {
                if edit_ops::align_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    Alignment::Bottom,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Aligned bottom");
                }
            }
            (true, "n") | (true, "N") => {
                ctx.main_menu.create_new_canvas();
            }
            (true, "o") | (true, "O") => {
                ctx.main_menu.open_file_dialog();
            }
            (true, "h") | (true, "H") if is_tauri => {
                if ctx.main_menu.open.get_untracked() {
                    ctx.main_menu.close_menu();
                } else {
                    ctx.main_menu.settings_open.set(false);
                    ctx.main_menu.open.set(true);
                }
            }
            (true, "1") if is_tauri => {
                ctx.main_menu.open_quick_slot(0);
            }
            (true, "2") if is_tauri => {
                ctx.main_menu.open_quick_slot(1);
            }
            (true, "3") if is_tauri => {
                ctx.main_menu.open_quick_slot(2);
            }
            (true, "s") | (true, "S") => {
                if shift {
                    crate::ui::file_ops::file_save_as(ctx.doc.clone());
                } else {
                    crate::ui::file_ops::file_save(ctx.doc.clone());
                }
            }
            (true, "t") | (true, "T") => {
                // The canvas owns the text-edit state and opens the editor.
                // This match arm claims Ctrl+T so the browser cannot open a tab.
            }
            (false, "?") => ctx.shortcuts_open.update(|v| *v = !*v),
            (false, "!") | (false, "1") if shift && !alt => {
                let screen = crate::util::window_size();
                let mut fitted = false;
                ctx.doc.scene.with_untracked(|s| {
                    ctx.viewport.update(|vp| {
                        fitted = vp.zoom_to_fit(s, screen);
                    });
                });
                if !fitted {
                    notify::info(ctx.doc.notifications, "Canvas is empty");
                }
            }
            (false, "@") | (false, "2") if shift && !alt => {
                let screen = crate::util::window_size();
                let ids = ctx.doc.selected_ids.get_untracked();
                let mut fitted = false;
                ctx.doc.scene.with_untracked(|s| {
                    ctx.viewport.update(|vp| {
                        fitted = vp.zoom_to_selection(s, &ids, screen);
                    });
                });
                if !fitted {
                    notify::info(
                        ctx.doc.notifications,
                        "Select elements to zoom to selection",
                    );
                }
            }
            (false, ")") | (false, "0") if shift && !alt => {
                ctx.viewport.update(|vp| vp.zoom = 1.0);
                notify::info(ctx.doc.notifications, "Zoom: 100%");
            }
            (false, "e") => ctx.canvas_mode.set(CanvasMode::Erase),
            (false, "1") => {
                ctx.selected_tool.set(Tool::Rectangle);
                ctx.canvas_mode.set(CanvasMode::Draw);
            }
            (false, "2") => {
                ctx.selected_tool.set(Tool::Ellipse);
                ctx.canvas_mode.set(CanvasMode::Draw);
            }
            (false, "3") => {
                ctx.selected_tool.set(Tool::Line);
                ctx.canvas_mode.set(CanvasMode::Draw);
            }
            (false, "4") => {
                ctx.selected_tool.set(Tool::Arrow);
                ctx.canvas_mode.set(CanvasMode::Draw);
            }
            (false, "5") => {
                ctx.selected_tool.set(Tool::Text);
                ctx.canvas_mode.set(CanvasMode::Draw);
            }
            (false, "f") => {
                ctx.selected_tool.set(Tool::Freehand);
                ctx.canvas_mode.set(CanvasMode::Draw);
            }
            (false, "d") => ctx.canvas_mode.set(CanvasMode::Draw),
            (false, "H") if shift && !alt => {
                if edit_ops::flip_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    edit_ops::FlipAxis::Horizontal,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Flipped horizontally");
                }
            }
            (false, "V") if shift && !alt => {
                if edit_ops::flip_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    edit_ops::FlipAxis::Vertical,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Flipped vertically");
                }
            }
            (false, "i") | (false, "I") if !alt => {
                if let Some(msg) = edit_ops::eyedrop_style_at(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    ctx.cursor_world.get_untracked(),
                    ctx.style_clipboard,
                    ctx.defaults,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, msg);
                }
            }
            (false, "c") | (false, "C") if alt => {
                if edit_ops::copy_style(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    ctx.cursor_world.get_untracked(),
                    ctx.style_clipboard,
                    Some(ctx.defaults),
                ) {
                    notify::info(ctx.doc.notifications, "Copied style");
                }
            }
            (false, "v") | (false, "V") if alt => {
                if edit_ops::paste_style(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    ctx.style_clipboard,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Pasted style");
                }
            }
            (true, "c") | (true, "C") if alt => {
                if edit_ops::copy_style(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    ctx.cursor_world.get_untracked(),
                    ctx.style_clipboard,
                    Some(ctx.defaults),
                ) {
                    notify::info(ctx.doc.notifications, "Copied style");
                }
            }
            (true, "v") | (true, "V") if alt => {
                if edit_ops::paste_style(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    ctx.style_clipboard,
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, "Pasted style");
                }
            }
            (true, "c") | (true, "C") => {
                if edit_ops::copy_selection(ctx.doc.scene, ctx.doc.selected_ids, ctx.clipboard) {
                    notify::info(ctx.doc.notifications, "Copied");
                }
            }
            (true, "l") | (true, "L") => {
                if shift {
                    let count = edit_ops::unlock_all(ctx.doc.scene, &ctx.push_snapshot);
                    if count > 0 {
                        notify::info(
                            ctx.doc.notifications,
                            if count == 1 {
                                "Unlocked 1 element".to_string()
                            } else {
                                format!("Unlocked {count} elements")
                            },
                        );
                    }
                } else if let Some(msg) = edit_ops::toggle_lock_selection(
                    ctx.doc.scene,
                    ctx.doc.selected_ids,
                    ctx.cursor_world.get_untracked(),
                    &ctx.push_snapshot,
                ) {
                    notify::info(ctx.doc.notifications, msg);
                }
            }
            (false, "Delete") | (false, "Backspace") => {
                let ids: Vec<_> = ctx.doc.selected_ids.with_untracked(|sel| {
                    ctx.doc.scene.with_untracked(|s| {
                        sel.iter()
                            .copied()
                            .filter(|&id| {
                                s.with_element(id, |el, _| !el.data().locked)
                                    .unwrap_or(false)
                            })
                            .collect()
                    })
                });
                if !ids.is_empty() {
                    (ctx.push_snapshot)();
                    ctx.doc.scene.update(|s| s.remove_elements(&ids));
                    ctx.doc.selected_ids.update(|sel| {
                        sel.retain(|id| !ids.contains(id));
                    });
                    notify::info(ctx.doc.notifications, "Deleted elements");
                }
            }
            _ => {}
        }
    };

    let _ = window_event_listener(ev::keydown, move |ev: ev::KeyboardEvent| {
        let key = ev.key();
        // Cmd on macOS, Ctrl elsewhere.
        let ctrl = ev.ctrl_key() || ev.meta_key();
        let shift = ev.shift_key();
        let alt = ev.alt_key();
        let in_input = ev.target().is_some_and(|target| is_text_input(&target));

        if shortcuts_open.get_untracked() {
            if !ctrl && key == "?" && !in_input {
                shortcuts_open.set(false);
            }
            return;
        }

        if ctrl && matches!(key.as_str(), "k" | "K") {
            if command_palette_open.get_untracked() {
                ev.prevent_default();
                command_palette_open.set(false);
                return;
            }
            if !modal_open.get_untracked() && !in_input {
                ev.prevent_default();
                command_palette_open.set(true);
                return;
            }
        }
        if command_palette_open.get_untracked() {
            return;
        }
        if ctrl && matches!(key.as_str(), "f" | "F") && !modal_open.get_untracked() {
            ev.prevent_default();
            find_open.set(true);
            return;
        }

        if modal_open.get_untracked() {
            if main_menu_open.get_untracked()
                && !unsaved_open.get_untracked()
                && !main_menu.theme_open.get_untracked()
                && !main_menu.whats_new_open.get_untracked()
                && !main_menu.has_blocking_sub_overlay()
            {
                let on_button = ev.target().is_some_and(|target| is_button_target(&target));
                let allow_global_in_menu = (ctrl
                    && matches!(
                        key.as_str(),
                        "n" | "N" | "o" | "O" | "1" | "2" | "3" | "h" | "H"
                    ))
                    || (!ctrl && key == "?" && !in_input);
                if allow_global_in_menu {
                    if is_browser_shortcut(&key, ctrl, alt, is_tauri) {
                        ev.prevent_default();
                    }
                    handle_shortcut(&key, ctrl, shift, alt);
                } else if handle_menu_shortcut(&key, ctrl, in_input, on_button) {
                    ev.prevent_default();
                }
            }
            return;
        }
        if key == "Tab" {
            if in_input {
                return;
            }
            ev.prevent_default();
            if canvas_mode.get_untracked() == CanvasMode::Draw {
                if let Some(tool) = next_tab_tool(selected_tool.get_untracked()) {
                    selected_tool.set(tool);
                }
            }
            return;
        }
        if in_input && !(ctrl && matches!(key.as_str(), "t" | "T")) {
            return;
        }
        // Let Ctrl+V fall through so the DOM `paste` event delivers clipboard data.
        let is_paste = ctrl && matches!(key.as_str(), "v" | "V");
        if is_browser_shortcut(&key, ctrl, alt, is_tauri) {
            ev.prevent_default();
        }
        if !is_paste {
            handle_shortcut(&key, ctrl, shift, alt);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{is_browser_shortcut, next_tab_tool, Tool};

    #[test]
    fn browser_shortcuts_are_claimed() {
        assert!(is_browser_shortcut("s", true, false, false));
        assert!(is_browser_shortcut("S", true, false, false));
        assert!(is_browser_shortcut("n", true, false, false));
        // Desktop-only shortcuts are claimed only in Tauri.
        assert!(is_browser_shortcut("1", true, false, true));
        assert!(is_browser_shortcut("h", true, false, true));
        assert!(!is_browser_shortcut("1", true, false, false));
        assert!(!is_browser_shortcut("h", true, false, false));
        assert!(is_browser_shortcut("ArrowLeft", true, true, false));
        assert!(is_browser_shortcut("Backspace", false, false, false));
        assert!(!is_browser_shortcut("s", false, false, false));
        assert!(!is_browser_shortcut("c", false, false, false));
        assert!(!is_browser_shortcut("v", true, false, false));
        assert!(!is_browser_shortcut("a", true, false, false));
    }

    #[test]
    fn tab_cycles_only_through_standard_drawing_tools() {
        assert!(matches!(
            next_tab_tool(Tool::Rectangle),
            Some(Tool::Ellipse)
        ));
        assert!(matches!(next_tab_tool(Tool::Text), Some(Tool::Rectangle)));
        assert!(next_tab_tool(Tool::Freehand).is_none());
    }
}
