//! Minimalist desktop Main Menu (home screen) displaying canvas previews
//! from the active save directory, quick-open slots, pins, metadata, and
//! collapsible extended settings.

mod card;
mod context;
mod data;
mod overlays;
#[cfg(test)]
mod tests;

pub use context::MainMenuContext;

use crate::tauri_bridge;
use crate::ui::components::{IconButton, LogoAnimation};
use crate::ui::{icon, styles};
use card::CanvasCard;
use data::{current_epoch_ms, filter_cards};
use leptos::*;
use overlays::{CardContextMenuOverlay, DeleteConfirmDialog, SettingsPopover};
use wasm_bindgen::JsCast;

fn focus_and_select_input(input_ref: NodeRef<leptos::html::Input>) {
    fn try_focus(input_ref: NodeRef<leptos::html::Input>, mut attempts: u32) {
        if let Some(el) = input_ref.get_untracked() {
            let _ = el.focus();
            el.select();
        } else if attempts < 10 {
            attempts += 1;
            leptos::leptos_dom::helpers::request_animation_frame(move || {
                try_focus(input_ref, attempts)
            });
        }
    }
    leptos::leptos_dom::helpers::request_animation_frame(move || try_focus(input_ref, 0));
}

/// Minimalist top-left button on the canvas to enter the desktop Main Menu.
/// Hidden in browser builds where local canvas directories do not exist.
#[component]
pub fn MainMenuButton(context: MainMenuContext) -> impl IntoView {
    if !tauri_bridge::is_tauri() {
        return view! {}.into_view();
    }

    let open = context.open;
    let on_open = {
        let context = context.clone();
        move || {
            context.settings_open.set(false);
            context.open.set(true);
        }
    };

    view! {
        <div
            class="fixed top-4 left-4 max-sm:top-2 max-sm:left-2 z-50 pointer-events-none"
            class:hidden=move || open.get()
        >
            <div class=format!("{} flex items-center pointer-events-auto", styles::PANEL)>
                <IconButton
                    on_click=on_open
                    title="Back to Main Menu (Ctrl+H)"
                    class=styles::BTN_COLLAPSE
                >
                    {icon::arrow_left()}
                </IconButton>
            </div>
        </div>
    }
    .into_view()
}

#[component]
pub fn MainMenu(context: MainMenuContext) -> impl IntoView {
    if !tauri_bridge::is_tauri() {
        return view! {}.into_view();
    }

    let open = context.open;
    let entries = context.entries;
    let loading = context.loading;
    let search_query = context.search_query;
    let pinned_only = context.pinned_only;
    let doc = context.doc.clone();
    let rename_input_ref: NodeRef<leptos::html::Input> = create_node_ref();
    let search_input_ref: NodeRef<leptos::html::Input> = create_node_ref();

    let ctx_effect = context.clone();
    let settings_signal = context.settings;
    let theme_memo = create_memo(move |_| settings_signal.with(|s| s.theme));
    create_effect(move |_| {
        let is_open = open.get();
        let _theme = theme_memo.get();
        if is_open {
            ctx_effect.refresh();
        }
    });

    {
        let renaming_path = context.renaming_path;
        create_effect(move |_| {
            if renaming_path.get().is_some() {
                focus_and_select_input(rename_input_ref);
            }
        });
    }

    {
        let focus_search_gen = context.focus_search_gen;
        create_effect(move |_| {
            if focus_search_gen.get() > 0 {
                focus_and_select_input(search_input_ref);
            }
        });
    }

    let startup_signal =
        create_rw_signal(context.settings.with_untracked(|s| s.open_home_on_start));
    {
        let settings = context.settings;
        create_effect(move |_| {
            let val = settings.with(|s| s.open_home_on_start);
            if startup_signal.get_untracked() != val {
                startup_signal.set(val);
            }
        });
        create_effect(move |_| {
            let val = startup_signal.get();
            if settings.with_untracked(|s| s.open_home_on_start) != val {
                settings.update(|s| s.open_home_on_start = val);
            }
        });
    }

    let filtered_cards = create_memo(move |_| {
        let q = search_query.get();
        let only_pinned = pinned_only.get();
        entries.with(|list| filter_cards(list, &q, only_pinned))
    });

    let ctx_stored = store_value(context.clone());

    (move || {
        if !open.get() {
            return view! {}.into_view();
        }

        let doc = doc.clone();

        view! {
            <div
                class="fixed inset-0 z-[55] bg-bg/95 backdrop-blur-md flex flex-col select-none animate-backdrop-in"
                role="dialog"
                aria-modal="true"
                aria-label="Main Menu"
            >
                // Full-width top bar: Logo top-left, Search center, Actions top-right
                <header class="relative z-20 w-full px-6 pt-5 pb-3 grid grid-cols-[auto_1fr] md:grid-cols-[1fr_auto_1fr] items-center gap-4 shrink-0">
                    <div class="flex items-center gap-2 min-w-0 justify-self-start">
                        <LogoAnimation size=34.0 show_text=false spinning=false animated=false />
                        <span class="text-sm font-semibold tracking-[0.14em] uppercase text-fg">"Inskea"</span>
                    </div>

                    <div class="relative flex items-center col-span-2 order-last md:order-none md:col-span-1 md:justify-self-center w-full md:w-[min(53rem,calc(100vw-31rem))]">
                        <span class="pointer-events-none absolute left-2.5 text-subtle">
                            {icon::search_small()}
                        </span>
                        <input
                            node_ref=search_input_ref
                            type="text"
                            placeholder="Filter canvases… (/)"
                            class="h-8 w-full pl-8 pr-7 rounded-md border border-border bg-surface/50 text-xs text-fg placeholder:text-subtle focus:outline-none focus:border-accent/60 transition-colors"
                            prop:value=move || search_query.get()
                            on:input=move |ev| search_query.set(event_target_value(&ev))
                            on:keydown=move |ev: web_sys::KeyboardEvent| {
                                if ev.key() == "Escape" {
                                    ev.stop_propagation();
                                    if !search_query.get_untracked().is_empty() {
                                        search_query.set(String::new());
                                    } else if let Some(el) = ev
                                        .target()
                                        .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok())
                                    {
                                        let _ = el.blur();
                                    }
                                } else if ev.key() == "Enter" {
                                    ev.stop_propagation();
                                    ctx_stored.with_value(|c| c.open_selected());
                                }
                            }
                        />
                        <Show when=move || !search_query.get().is_empty()>
                            <button
                                type="button"
                                class="absolute right-1.5 flex items-center justify-center w-5 h-5 rounded text-subtle hover:text-fg transition-colors"
                                title="Clear filter"
                                on:click=move |_| search_query.set(String::new())
                            >
                                <span class="scale-75 flex">{icon::close()}</span>
                            </button>
                        </Show>
                    </div>

                    <div class="flex items-center gap-2 relative justify-self-end">
                        <button
                            type="button"
                            class=styles::BTN_TEXT_ACTIVE
                            on:click=move |_| ctx_stored.with_value(|c| c.create_new_canvas())
                            title="New Canvas (Ctrl+N)"
                        >
                            <span class="flex items-center gap-1.5">
                                {icon::plus_small()}
                                <span>"New"</span>
                            </span>
                        </button>
                        <button
                            type="button"
                            class=format!("{} whitespace-nowrap", styles::BTN_TEXT)
                            on:click=move |_| ctx_stored.with_value(|c| c.open_file_dialog())
                            title="Open from computer (Ctrl+O)"
                        >
                            "Open"
                        </button>

                        <SettingsPopover ctx=ctx_stored startup_signal=startup_signal />

                        <button
                            type="button"
                            class="flex items-center justify-center h-8 w-8 rounded-md text-subtle hover:text-fg hover:bg-surface/50 transition-colors"
                            on:click=move |_| ctx_stored.with_value(|c| c.close_menu())
                            title="Back to Canvas (Esc)"
                        >
                            {icon::close()}
                        </button>
                    </div>
                </header>

                <div class="flex-1 overflow-y-auto">
                    <div class="max-w-4xl w-full mx-auto px-6 pt-4 pb-12 flex flex-col gap-4">
                        // Filter bar below header: Pins filter on left, count on right
                        <div class="flex items-center justify-between gap-3 border-b border-border/50 pb-3">
                            <div class="flex items-center gap-1.5">
                                <button
                                    type="button"
                                    class=move || {
                                        if !pinned_only.get() {
                                            "h-7 px-2.5 rounded-md border border-accent/50 text-accent bg-accent/10 text-xs transition-colors"
                                        } else {
                                            "h-7 px-2.5 rounded-md border border-transparent text-subtle hover:text-fg hover:bg-surface/50 text-xs transition-colors"
                                        }
                                    }
                                    on:click=move |_| pinned_only.set(false)
                                >
                                    "All"
                                </button>
                                <button
                                    type="button"
                                    class=move || {
                                        if pinned_only.get() {
                                            "h-7 px-2.5 rounded-md border border-accent/50 text-accent bg-accent/10 text-xs flex items-center gap-1.5 transition-colors"
                                        } else {
                                            "h-7 px-2.5 rounded-md border border-transparent text-subtle hover:text-fg hover:bg-surface/50 text-xs flex items-center gap-1.5 transition-colors"
                                        }
                                    }
                                    on:click=move |_| pinned_only.update(|v| *v = !*v)
                                    title="Show pinned only"
                                >
                                    {move || icon::pin_small(pinned_only.get())}
                                    <span>"Pinned"</span>
                                </button>
                            </div>

                            <span class="text-[11px] text-subtle tabular-nums">
                                {move || {
                                    let shown = filtered_cards.with(Vec::len);
                                    let total = entries.with(Vec::len);
                                    if total == 0 {
                                        String::new()
                                    } else if shown == total {
                                        format!("{total} {}", if total == 1 { "canvas" } else { "canvases" })
                                    } else {
                                        format!("{shown} of {total}")
                                    }
                                }}
                            </span>
                        </div>

                        // Card Grid
                        <main class="w-full">
                            {move || {
                                let cards = filtered_cards.get();
                                if loading.get() && cards.is_empty() {
                                    return view! {
                                        <div class="py-24 text-center text-xs text-subtle">"Loading canvases…"</div>
                                    }
                                    .into_view();
                                }
                                if cards.is_empty() {
                                    let has_any = entries.with(|list| !list.is_empty());
                                    if has_any {
                                        return view! {
                                            <div class="py-24 text-center space-y-3">
                                                <p class="text-sm text-fg">"No matching canvases"</p>
                                                <button
                                                    type="button"
                                                    class=styles::BTN_TEXT
                                                    on:click=move |_| {
                                                        search_query.set(String::new());
                                                        pinned_only.set(false);
                                                    }
                                                >
                                                    "Clear filters"
                                                </button>
                                            </div>
                                        }
                                        .into_view();
                                    }
                                    return view! {
                                        <div class="py-24 text-center space-y-2">
                                            <p class="text-sm text-fg">"No canvases found"</p>
                                            <p class="text-xs text-subtle">
                                                "Create a new board with Ctrl+N or change the save folder in settings."
                                            </p>
                                        </div>
                                    }
                                    .into_view();
                                }

                                let now_ms = current_epoch_ms();
                                let active_path = doc.saved_path.get();

                                view! {
                                    <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
                                        {cards.into_iter().map(|(global_idx, card)| {
                                            let is_open = active_path.as_deref() == Some(card.path.as_str());
                                            view! {
                                                <CanvasCard
                                                    card=card
                                                    global_idx=global_idx
                                                    now_ms=now_ms
                                                    is_open=is_open
                                                    rename_input_ref=rename_input_ref
                                                    ctx=ctx_stored
                                                />
                                            }
                                        }).collect::<Vec<_>>()}
                                    </div>
                                }
                                .into_view()
                            }}
                        </main>
                    </div>
                </div>

                <CardContextMenuOverlay ctx=ctx_stored />
                <DeleteConfirmDialog ctx=ctx_stored />
            </div>
        }
        .into_view()
    })
    .into_view()
}

/// Persistent 5-second undo bar shown at the bottom after deleting a canvas.
#[component]
pub fn DeleteUndoBanner(context: MainMenuContext) -> impl IntoView {
    if !tauri_bridge::is_tauri() {
        return view! {}.into_view();
    }

    let delete_undo = context.delete_undo;
    let ctx_stored = store_value(context);
    let each_undo = move || delete_undo.get().into_iter().collect::<Vec<_>>();

    view! {
        <div class="fixed bottom-4 left-1/2 -translate-x-1/2 z-[72] flex flex-col items-center pointer-events-none">
            <For each=each_undo key=|u| u.id let:undo>
                <div class="pointer-events-auto relative overflow-hidden rounded-lg border border-border bg-panel/95 backdrop-blur-md shadow-xl px-3.5 py-2 flex items-center gap-3 text-xs text-fg animate-section-in">
                    <span class="truncate max-w-56">
                        "Deleted \"" {undo.name} "\""
                    </span>
                    <button
                        type="button"
                        class="px-2.5 py-1 rounded border border-border bg-surface/60 text-fg font-medium hover:bg-surface hover:border-subtle transition-colors shrink-0"
                        on:click=move |_| ctx_stored.with_value(|c| c.undo_delete())
                    >
                        "Undo"
                    </button>
                    <div class="pointer-events-none absolute inset-x-0 bottom-0 h-[2px] bg-white animate-undo-shrink"></div>
                </div>
            </For>
        </div>
    }
    .into_view()
}
