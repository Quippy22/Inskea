//! Main Menu popover, context menu, and confirmation dialog overlays.

use super::context::MainMenuContext;
use crate::tauri_bridge;
use crate::ui::components::SegmentedControl;
use crate::ui::{icon, styles};
use leptos::*;
use wasm_bindgen_futures::spawn_local;

#[component]
pub(super) fn SettingsPopover(
    ctx: StoredValue<MainMenuContext>,
    startup_signal: RwSignal<bool>,
) -> impl IntoView {
    let settings_open = ctx.with_value(|c| c.settings_open);
    let startup_opts = &[(true, "Menu"), (false, "Blank")];

    view! {
        <div class="relative">
            <button
                type="button"
                class=move || {
                    if settings_open.get() {
                        "flex items-center justify-center h-8 w-8 rounded-md border border-accent text-accent bg-accent/10 transition-colors"
                    } else {
                        "flex items-center justify-center h-8 w-8 rounded-md border border-border text-subtle hover:text-fg hover:bg-surface/50 transition-colors"
                    }
                }
                on:click=move |_| settings_open.update(|v| *v = !*v)
                title="Directory & App Settings"
            >
                {icon::gear()}
            </button>

            <Show when=move || settings_open.get()>
                <div
                    class="fixed inset-0 z-10"
                    on:click=move |_| settings_open.set(false)
                ></div>
                <div class="absolute right-0 top-full mt-2 z-20 w-72 rounded-lg bg-panel/95 backdrop-blur-md border border-border shadow-xl p-4 space-y-3 animate-dropdown-in">
                    <div class="space-y-1.5">
                        <div class="flex items-center justify-between">
                            <span class=styles::SETTINGS_LABEL>"Save directory"</span>
                            {move || {
                                ctx.with_value(|c| c.save_dir.get().is_some()).then(|| view! {
                                    <button
                                        type="button"
                                        class="text-[11px] text-subtle hover:text-accent transition-colors"
                                        on:click=move |_| ctx.with_value(|c| c.reset_save_dir())
                                    >
                                        "Reset"
                                    </button>
                                })
                            }}
                        </div>
                        <div
                            class="rounded-md border border-border bg-bg/70 px-2.5 py-1.5 font-mono text-[11px] text-fg truncate"
                            title=move || ctx.with_value(|c| c.effective_dir.get())
                        >
                            {move || {
                                let d = ctx.with_value(|c| c.effective_dir.get());
                                if d.is_empty() { "Default".to_string() } else { d }
                            }}
                        </div>
                        <div class="flex gap-1.5">
                            <button
                                type="button"
                                class="flex-1 h-7 rounded-md border border-border text-xs text-fg hover:bg-surface/60 transition-colors"
                                on:click=move |_| ctx.with_value(|c| c.change_save_dir())
                            >
                                "Change…"
                            </button>
                            <button
                                type="button"
                                class="flex-1 h-7 rounded-md border border-border text-xs text-fg hover:bg-surface/60 transition-colors"
                                on:click=move |_| {
                                    let dir = ctx.with_value(|c| c.save_dir.get_untracked());
                                    spawn_local(async move {
                                        let _ = tauri_bridge::open_directory(dir.as_deref()).await;
                                    });
                                }
                            >
                                "Open Folder"
                            </button>
                        </div>
                    </div>

                    <div class="h-px bg-border/70"></div>

                    <div class="flex items-center justify-between">
                        <span class=styles::SETTINGS_LABEL>"On launch"</span>
                        <SegmentedControl options=startup_opts active=startup_signal />
                    </div>

                    <div class="h-px bg-border/70"></div>

                    <div class="flex gap-1.5">
                        <button
                            type="button"
                            class="flex-1 h-7 rounded-md border border-border text-[11px] text-subtle hover:text-fg hover:bg-surface/60 transition-colors"
                            on:click=move |_| {
                                settings_open.set(false);
                                ctx.with_value(|c| c.theme_open.set(true));
                            }
                        >
                            "Theme"
                        </button>
                        <button
                            type="button"
                            class="flex-1 h-7 rounded-md border border-border text-[11px] text-subtle hover:text-fg hover:bg-surface/60 transition-colors"
                            on:click=move |_| {
                                settings_open.set(false);
                                ctx.with_value(|c| c.shortcuts_open.set(true));
                            }
                        >
                            "Shortcuts"
                        </button>
                        <button
                            type="button"
                            class="flex-1 h-7 rounded-md border border-border text-[11px] text-subtle hover:text-fg hover:bg-surface/60 transition-colors"
                            on:click=move |_| {
                                settings_open.set(false);
                                ctx.with_value(|c| c.whats_new_open.set(true));
                            }
                        >
                            "What's New"
                        </button>
                    </div>
                </div>
            </Show>
        </div>
    }
}

#[component]
pub(super) fn CardContextMenuOverlay(ctx: StoredValue<MainMenuContext>) -> impl IntoView {
    move || {
        let menu_sig = ctx.with_value(|c| c.menu);
        let Some(m) = menu_sig.get() else {
            return view! {}.into_view();
        };
        let size = crate::util::window_size();
        let left = m.x.min(size.x - 196.0).max(8.0);
        let top = m.y.min(size.y - 220.0).max(8.0);
        let style = format!("left:{left}px;top:{top}px;");
        let path_stored = store_value(m.path);
        let name_stored = store_value(m.name);

        view! {
            <>
                <div
                    class="fixed inset-0 z-[58]"
                    on:click=move |_| menu_sig.set(None)
                    on:contextmenu=move |ev| {
                        ev.prevent_default();
                        menu_sig.set(None);
                    }
                ></div>
                <div
                    class="fixed z-[59] min-w-44 rounded-lg bg-panel/95 backdrop-blur-md border border-border shadow-xl py-1 text-xs"
                    style=style
                    role="menu"
                >
                    <button
                        class=styles::MENU_ITEM
                        role="menuitem"
                        on:click=move |_| ctx.with_value(|c| c.open_canvas(path_stored.get_value()))
                    >
                        <span>"Open"</span>
                    </button>
                    <button
                        class=styles::MENU_ITEM
                        role="menuitem"
                        on:click=move |_| {
                            menu_sig.set(None);
                            ctx.with_value(|c| c.toggle_pin(path_stored.get_value(), m.pinned));
                        }
                    >
                        <span>{if m.pinned { "Unpin" } else { "Pin to top" }}</span>
                    </button>
                    <button
                        class=styles::MENU_ITEM
                        role="menuitem"
                        on:click=move |_| {
                            ctx.with_value(|c| {
                                c.begin_rename(path_stored.get_value(), name_stored.get_value())
                            })
                        }
                    >
                        <span>"Rename"</span>
                    </button>
                    <button
                        class=styles::MENU_ITEM
                        role="menuitem"
                        on:click=move |_| {
                            menu_sig.set(None);
                            ctx.with_value(|c| c.choose_custom_preview(path_stored.get_value()));
                        }
                    >
                        <span class="flex items-center gap-2">
                            {icon::image_small()}
                            <span>"Set Cover Image…"</span>
                        </span>
                    </button>
                    {m.has_custom_preview.then(|| view! {
                        <button
                            class=styles::MENU_ITEM
                            role="menuitem"
                            on:click=move |_| {
                                menu_sig.set(None);
                                ctx.with_value(|c| c.clear_custom_preview(path_stored.get_value()));
                            }
                        >
                            <span>"Reset Cover to Board"</span>
                        </button>
                    })}
                    <div class="h-px bg-border/60 my-1"></div>
                    <button
                        class="flex items-center justify-between w-full text-left px-4 py-1.5 text-xs text-red hover:bg-red/10 transition-colors"
                        role="menuitem"
                        on:click=move |_| {
                            ctx.with_value(|c| {
                                c.request_delete(path_stored.get_value(), name_stored.get_value())
                            });
                        }
                    >
                        <span>"Delete"</span>
                        <span class="text-red">{icon::trash_small()}</span>
                    </button>
                </div>
            </>
        }
        .into_view()
    }
}

#[component]
pub(super) fn DeleteConfirmDialog(ctx: StoredValue<MainMenuContext>) -> impl IntoView {
    move || {
        let pending_sig = ctx.with_value(|c| c.pending_delete);
        let Some(pending) = pending_sig.get() else {
            return view! {}.into_view();
        };
        view! {
            <>
                <div
                    class="fixed inset-0 z-[60] bg-black/40"
                    on:click=move |_| pending_sig.set(None)
                ></div>
                <div class="fixed inset-0 z-[61] grid place-items-center pointer-events-none">
                    <div
                        class=format!("{} w-80 p-5", styles::PANEL)
                        role="dialog"
                        aria-modal="true"
                        aria-label="Delete canvas"
                    >
                        <h2 class="text-sm font-medium text-fg">"Delete canvas"</h2>
                        <p class="mt-2 text-xs text-subtle">
                            "Delete \"" {pending.name} "\"? This removes the file from disk."
                        </p>
                        <div class="mt-5 flex justify-end gap-2">
                            <button
                                type="button"
                                class=styles::BTN_TEXT
                                autofocus=true
                                on:click=move |_| pending_sig.set(None)
                            >
                                "Cancel"
                            </button>
                            <button
                                type="button"
                                class="flex items-center justify-center h-8 px-3 text-xs font-medium rounded-md border border-red bg-red text-bg hover:bg-red/90 transition-colors"
                                on:click=move |_| ctx.with_value(|c| c.confirm_delete())
                            >
                                "Delete"
                            </button>
                        </div>
                    </div>
                </div>
            </>
        }
        .into_view()
    }
}
