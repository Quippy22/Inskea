//! Main Menu popover, context menu, and confirmation dialog overlays.

use super::context::MainMenuContext;
use crate::ui::components::ContextMenuOverlay;
use crate::ui::settings::{SettingsModal, UpdateController};
use crate::ui::{icon, styles};
use leptos::*;

#[component]
pub(super) fn SettingsPopover(
    ctx: StoredValue<MainMenuContext>,
    updater: UpdateController,
) -> impl IntoView {
    let settings_open = ctx.with_value(|c| c.settings_open);
    let updater_badge = store_value(updater.clone());
    let menu_ctx = ctx.get_value();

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
                title="Settings"
            >
                {icon::gear()}
            </button>
            <Show when=move || updater_badge.with_value(UpdateController::has_pending_update)>
                <span
                    class="pointer-events-none absolute -top-0.5 -right-0.5 h-2 w-2 rounded-full bg-accent"
                    title="Update available"
                ></span>
            </Show>

            <SettingsModal
                open=settings_open
                settings=menu_ctx.settings
                updater=updater
                theme_open=menu_ctx.theme_open
                shortcuts_open=menu_ctx.shortcuts_open
                whats_new_open=menu_ctx.whats_new_open
                notifications=menu_ctx.doc.notifications
                main_menu=menu_ctx
            />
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
        let path_stored = store_value(m.path);
        let name_stored = store_value(m.name);

        view! {
            <ContextMenuOverlay
                x=m.x
                y=m.y
                est_width=196.0
                est_height=220.0
                on_close=Callback::new(move |_| menu_sig.set(None))
                backdrop_z="z-[58]"
                menu_z="z-[59]"
                menu_class="min-w-44 backdrop-blur-md text-xs"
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
            </ContextMenuOverlay>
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
