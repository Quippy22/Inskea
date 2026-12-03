use crate::hotkeys::{
    EDIT_SHORTCUTS, FILE_SHORTCUTS, MAIN_MENU_SHORTCUTS, MODE_SHORTCUTS, TOOL_SHORTCUTS,
};
use crate::tauri_bridge;
use crate::ui::icon;
use leptos::*;

fn shortcut_section(title: &'static str, rows: &'static [(&'static str, &'static str)]) -> View {
    view! {
        <div class="min-w-0">
            <h3 class="text-xs font-semibold text-subtle uppercase tracking-wider mb-2">{title}</h3>
            <table class="text-sm">
                <tbody>
                    {rows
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
    }
    .into_view()
}

#[component]
pub fn ShortcutsModal(shortcuts_open: RwSignal<bool>) -> impl IntoView {
    let is_tauri = tauri_bridge::is_tauri();
    move || {
        if !shortcuts_open.get() {
            return view! {}.into_view();
        }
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
                            {shortcut_section("Shapes", TOOL_SHORTCUTS)}
                            {shortcut_section("Modes", MODE_SHORTCUTS)}
                            {shortcut_section("File", FILE_SHORTCUTS)}
                            {shortcut_section("Edit", EDIT_SHORTCUTS)}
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
        }
        .into_view()
    }
}
