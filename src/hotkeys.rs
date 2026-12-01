use crate::canvas::CanvasMode;
use crate::document::DocContext;
use crate::edit_ops::{self, Clipboard};
use crate::model::{Alignment, Distribution, Point};
use crate::tauri_bridge;
use crate::ui::dock::Tool;
use crate::ui::{icon, notify, MainMenuContext};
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
    ("Alt + drag", "Snap to grid"),
    ("?", "Keyboard shortcuts"),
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
    ("Ctrl+D", "Duplicate"),
    ("Ctrl+T", "Add or edit element text"),
    ("Ctrl+G", "Group"),
    ("Ctrl+Shift+G", "Ungroup"),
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
    pub eraser_active: RwSignal<bool>,
    pub doc: DocContext,
    pub main_menu: MainMenuContext,
    pub clipboard: RwSignal<Clipboard>,
    pub cursor_world: RwSignal<Point>,
    pub shortcuts_open: RwSignal<bool>,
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
/// Open File, New Window, bookmark, find-next, clipboard, history).
fn is_browser_shortcut(key: &str, ctrl: bool, alt: bool) -> bool {
    if ctrl {
        return matches!(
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
                | "h"
                | "H"
                | "1"
                | "2"
                | "3"
        ) || (alt && matches!(key, "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown"));
    }
    matches!(key, "Delete" | "Backspace")
}

fn is_text_input(target: &web_sys::EventTarget) -> bool {
    let node = target.clone().dyn_into::<web_sys::Node>();
    if let Ok(node) = node {
        if let Some(el) = node.dyn_ref::<web_sys::HtmlElement>() {
            let tag = el.tag_name().to_lowercase();
            if tag == "input" || tag == "textarea" {
                return true;
            }
            if el.get_attribute("contenteditable").as_deref() == Some("true") {
                return true;
            }
        }
    }
    false
}

fn is_button_target(target: &web_sys::EventTarget) -> bool {
    target
        .clone()
        .dyn_into::<web_sys::HtmlElement>()
        .ok()
        .is_some_and(|el| el.tag_name().eq_ignore_ascii_case("button"))
}

pub fn register_hotkeys(ctx: HotkeysContext) {
    let main_menu_open = ctx.main_menu.open;
    let main_menu = ctx.main_menu.clone();
    let shortcuts_open = ctx.shortcuts_open;
    let modal_open = ctx.modal_open;
    let unsaved_open = ctx.unsaved_open;
    let canvas_mode = ctx.canvas_mode;
    let eraser_active = ctx.eraser_active;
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
        // Any plain mode or tool shortcut leaves the dock's eraser toggle.
        if !ctrl
            && !shift
            && matches!(
                key,
                "s" | "a" | "d" | "e" | "1" | "2" | "3" | "4" | "5" | "f"
            )
        {
            ctx.eraser_active.set(false);
        }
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
            (true, "h") | (true, "H") if tauri_bridge::is_tauri() => {
                if ctx.main_menu.open.get_untracked() {
                    ctx.main_menu.close_menu();
                } else {
                    ctx.main_menu.settings_open.set(false);
                    ctx.main_menu.open.set(true);
                }
            }
            (true, "1") if tauri_bridge::is_tauri() => {
                ctx.main_menu.open_quick_slot(0);
            }
            (true, "2") if tauri_bridge::is_tauri() => {
                ctx.main_menu.open_quick_slot(1);
            }
            (true, "3") if tauri_bridge::is_tauri() => {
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
            // Escape is handled by the canvas, which owns the interaction state.
            (false, "Escape") => {}
            (true, "c") | (true, "C") => {
                edit_ops::copy_selection(ctx.doc.scene, ctx.doc.selected_ids, ctx.clipboard);
                notify::info(ctx.doc.notifications, "Copied");
            }
            (true, "v") | (true, "V") => {
                let count_before = ctx.doc.scene.with_untracked(|s| s.element_count());
                edit_ops::paste_clipboard(
                    ctx.doc.scene,
                    ctx.clipboard,
                    ctx.doc.selected_ids,
                    &ctx.push_snapshot,
                    ctx.cursor_world,
                );
                if ctx.doc.scene.with_untracked(|s| s.element_count()) > count_before {
                    notify::info(ctx.doc.notifications, "Pasted");
                }
            }
            (false, "Delete") | (false, "Backspace") => {
                let ids = ctx.doc.selected_ids.get();
                if !ids.is_empty() {
                    (ctx.push_snapshot)();
                    ctx.doc.scene.update(|s| s.remove_elements(&ids));
                    ctx.doc.selected_ids.set(Vec::new());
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
                    if is_browser_shortcut(&key, ctrl, alt) {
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
            ev.prevent_default();
            if in_input {
                return;
            }
            if canvas_mode.get() == CanvasMode::Draw && !eraser_active.get() {
                if let Some(tool) = next_tab_tool(selected_tool.get()) {
                    selected_tool.set(tool);
                }
            }
            return;
        }
        if in_input && !(ctrl && matches!(key.as_str(), "t" | "T")) {
            return;
        }
        let is_paste = ctrl && matches!(key.as_str(), "v" | "V");
        if is_browser_shortcut(&key, ctrl, alt) {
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
        assert!(is_browser_shortcut("s", true, false));
        assert!(is_browser_shortcut("S", true, false));
        assert!(is_browser_shortcut("n", true, false));
        assert!(is_browser_shortcut("1", true, false));
        assert!(is_browser_shortcut("h", true, false));
        assert!(is_browser_shortcut("ArrowLeft", true, true));
        assert!(is_browser_shortcut("Backspace", false, false));
        assert!(!is_browser_shortcut("s", false, false));
        assert!(!is_browser_shortcut("c", false, false));
        assert!(!is_browser_shortcut("v", true, false));
        assert!(!is_browser_shortcut("a", true, false));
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

#[component]
pub fn ShortcutsModal(shortcuts_open: RwSignal<bool>) -> impl IntoView {
    let is_tauri = tauri_bridge::is_tauri();
    move || {
        if shortcuts_open.get() {
            view! {
                <>
                    <div
                        class="fixed inset-0 z-[60] bg-black/40"
                        on:click=move |_| shortcuts_open.set(false)
                    ></div>
                    <div class="fixed inset-0 z-[61] grid place-items-center pointer-events-none">
                        <div class="relative pointer-events-auto rounded-lg bg-panel/95 backdrop-blur-sm border border-border shadow-xl py-5 px-7 max-w-4xl w-full mx-4 max-h-[85vh] overflow-y-auto">
                            <button
                                class="absolute top-3 right-3 text-subtle hover:text-fg transition-colors"
                                on:click=move |_| shortcuts_open.set(false)
                                title="Close"
                            >
                                {icon::close()}
                            </button>
                            <h2 class="text-lg font-semibold mb-4">"Keyboard Shortcuts"</h2>
                            <div class="grid grid-cols-1 sm:grid-cols-2 lg:flex lg:justify-between gap-x-8 gap-y-6">
                                <div class="min-w-0">
                                    <h3 class="text-xs font-semibold text-subtle uppercase tracking-wider mb-2">
                                        "Shapes"
                                    </h3>
                                    <table class="text-sm">
                                        <tbody>
                                            {TOOL_SHORTCUTS
                                                .iter()
                                                .map(|(key, desc)| {
                                                    view! {
                                                        <tr>
                                                            <td class="py-1 pr-4 font-mono text-accent whitespace-nowrap align-top">
                                                                {*key}
                                                            </td>
                                                            <td class="py-1 text-fg align-top">{*desc}</td>
                                                        </tr>
                                                    }
                                                })
                                                .collect::<Vec<_>>()}
                                        </tbody>
                                    </table>
                                </div>
                                <div class="min-w-0">
                                    <h3 class="text-xs font-semibold text-subtle uppercase tracking-wider mb-2">
                                        "Modes"
                                    </h3>
                                    <table class="text-sm">
                                        <tbody>
                                            {MODE_SHORTCUTS
                                                .iter()
                                                .map(|(key, desc)| {
                                                    view! {
                                                        <tr>
                                                            <td class="py-1 pr-4 font-mono text-accent whitespace-nowrap align-top">
                                                                {*key}
                                                            </td>
                                                            <td class="py-1 text-fg align-top">{*desc}</td>
                                                        </tr>
                                                    }
                                                })
                                                .collect::<Vec<_>>()}
                                        </tbody>
                                    </table>
                                </div>
                                <div class="min-w-0">
                                    <h3 class="text-xs font-semibold text-subtle uppercase tracking-wider mb-2">
                                        "File"
                                    </h3>
                                    <table class="text-sm">
                                        <tbody>
                                            {FILE_SHORTCUTS
                                                .iter()
                                                .map(|(key, desc)| {
                                                    view! {
                                                        <tr>
                                                            <td class="py-1 pr-4 font-mono text-accent whitespace-nowrap align-top">
                                                                {*key}
                                                            </td>
                                                            <td class="py-1 text-fg align-top">{*desc}</td>
                                                        </tr>
                                                    }
                                                })
                                                .collect::<Vec<_>>()}
                                        </tbody>
                                    </table>
                                </div>
                                <div class="min-w-0">
                                    <h3 class="text-xs font-semibold text-subtle uppercase tracking-wider mb-2">
                                        "Edit"
                                    </h3>
                                    <table class="text-sm">
                                        <tbody>
                                            {EDIT_SHORTCUTS
                                                .iter()
                                                .map(|(key, desc)| {
                                                    view! {
                                                        <tr>
                                                            <td class="py-1 pr-4 font-mono text-accent whitespace-nowrap align-top">
                                                                {*key}
                                                            </td>
                                                            <td class="py-1 text-fg align-top">{*desc}</td>
                                                        </tr>
                                                    }
                                                })
                                                .collect::<Vec<_>>()}
                                        </tbody>
                                    </table>
                                </div>
                            </div>
                            {is_tauri.then(|| view! {
                                <div class="mt-6 pt-5 border-t border-border/60">
                                    <h3 class="text-xs font-semibold text-subtle uppercase tracking-wider mb-2">
                                        "Main Menu"
                                    </h3>
                                    <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-x-8 gap-y-1 text-sm">
                                        {MAIN_MENU_SHORTCUTS
                                            .iter()
                                            .map(|(key, desc)| {
                                                view! {
                                                    <div class="flex items-baseline gap-4 py-1">
                                                        <span class="font-mono text-accent whitespace-nowrap shrink-0">
                                                            {*key}
                                                        </span>
                                                        <span class="text-fg">{*desc}</span>
                                                    </div>
                                                }
                                            })
                                            .collect::<Vec<_>>()}
                                    </div>
                                </div>
                            })}
                        </div>
                    </div>
                </>
            }.into_view()
        } else {
            view! {}.into_view()
        }
    }
}
