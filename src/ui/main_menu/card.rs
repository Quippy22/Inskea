//! Single canvas preview card in the Main Menu grid.

use super::context::MainMenuContext;
use super::data::{format_file_size, format_relative_time, CanvasCardData, CardContextMenu};
use crate::ui::icon;
use leptos::*;
use wasm_bindgen::JsCast;

#[component]
pub(super) fn CanvasCard(
    card: CanvasCardData,
    global_idx: usize,
    now_ms: u64,
    is_open: bool,
    rename_input_ref: NodeRef<leptos::html::Input>,
    ctx: StoredValue<MainMenuContext>,
) -> impl IntoView {
    let thumbnails = ctx.with_value(|c| c.thumbnails);
    let failed_thumbs = ctx.with_value(|c| c.failed_thumbs);
    let selected_path = ctx.with_value(|c| c.selected_path);

    let pinned = card.pinned;
    let element_count = card.element_count;
    let has_custom = card.custom_preview_path.is_some();
    let quick_badge = (global_idx < 3).then(|| format!("Ctrl+{}", global_idx + 1));

    let ts = card.last_opened_ms.unwrap_or(0).max(card.modified_ms);
    let meta_line = format!(
        "{} {} · {} · {}",
        card.element_count,
        if card.element_count == 1 {
            "item"
        } else {
            "items"
        },
        format_file_size(card.size_bytes),
        format_relative_time(ts, now_ms),
    );

    let path_stored = store_value(card.path);
    let name_stored = store_value(card.name);

    let open_context_menu = move |x: f64, y: f64| {
        ctx.with_value(|c| {
            c.menu.set(Some(CardContextMenu {
                path: path_stored.get_value(),
                name: name_stored.get_value(),
                pinned,
                has_custom_preview: has_custom,
                x,
                y,
            }));
        });
    };

    let card_border = move || {
        let is_selected = path_stored
            .with_value(|p| selected_path.with(|sel| sel.as_deref() == Some(p.as_str())));
        if is_selected {
            "group relative rounded-lg border border-accent ring-2 ring-accent/40 bg-panel/80 overflow-hidden transition-colors cursor-pointer"
        } else if is_open {
            "group relative rounded-lg border border-accent/60 bg-panel/60 hover:bg-panel/90 overflow-hidden transition-colors cursor-pointer"
        } else {
            "group relative rounded-lg border border-border/80 bg-panel/45 hover:border-subtle hover:bg-panel/80 overflow-hidden transition-colors cursor-pointer"
        }
    };

    view! {
        <div
            class=card_border
            on:click=move |_| {
                let renaming_this = path_stored.with_value(|p| {
                    ctx.with_value(|c| {
                        c.renaming_path
                            .with_untracked(|rp| rp.as_deref() == Some(p.as_str()))
                    })
                });
                if !renaming_this {
                    ctx.with_value(|c| c.open_canvas(path_stored.get_value()));
                }
            }
            on:contextmenu=move |ev: web_sys::MouseEvent| {
                ev.prevent_default();
                ev.stop_propagation();
                open_context_menu(ev.client_x() as f64, ev.client_y() as f64);
            }
        >
            <div class="relative aspect-[16/10] bg-surface/50 border-b border-border/60 overflow-hidden flex items-center justify-center">
                {move || {
                    let thumb_url = path_stored
                        .with_value(|p| thumbnails.with(|m| m.get(p).cloned()));
                    if let Some(url) = thumb_url {
                        view! {
                            <img
                                src=url
                                alt=""
                                class="w-full h-full object-contain"
                                draggable="false"
                            />
                        }
                        .into_view()
                    } else if element_count == 0
                        || path_stored.with_value(|p| failed_thumbs.with(|s| s.contains(p)))
                    {
                        view! {
                            <div class="w-16 h-10 rounded border border-dashed border-border/80"></div>
                        }
                        .into_view()
                    } else {
                        view! {
                            <span class="text-[11px] text-subtle">"Rendering…"</span>
                        }
                        .into_view()
                    }
                }}

                {quick_badge.map(|b| view! {
                    <span class="absolute top-2 left-2 px-1.5 py-0.5 rounded bg-bg/75 backdrop-blur-sm border border-border/70 font-mono text-[10px] text-subtle">
                        {b}
                    </span>
                })}

                <div class="absolute top-2 right-2 flex items-center gap-1">
                    <button
                        type="button"
                        class=if pinned {
                            "p-1.5 rounded-md bg-bg/80 backdrop-blur-sm text-accent border border-accent/40 transition-opacity"
                        } else {
                            "p-1.5 rounded-md bg-bg/80 backdrop-blur-sm text-subtle hover:text-fg border border-border/70 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 transition-opacity"
                        }
                        title=if pinned { "Unpin" } else { "Pin" }
                        on:click=move |ev: web_sys::MouseEvent| {
                            ev.stop_propagation();
                            ctx.with_value(|c| c.toggle_pin(path_stored.get_value(), pinned));
                        }
                    >
                        {icon::pin_small(pinned)}
                    </button>
                    <button
                        type="button"
                        class="p-1.5 rounded-md bg-bg/80 backdrop-blur-sm text-subtle hover:text-fg border border-border/70 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 transition-opacity"
                        title="More actions"
                        aria-label="More actions"
                        on:click=move |ev: web_sys::MouseEvent| {
                            ev.stop_propagation();
                            let (x, y) = ev
                                .current_target()
                                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                                .map(|el| {
                                    let r = el.get_bounding_client_rect();
                                    (r.left(), r.bottom() + 4.0)
                                })
                                .unwrap_or((ev.client_x() as f64, ev.client_y() as f64));
                            open_context_menu(x, y);
                        }
                    >
                        {icon::more_small()}
                    </button>
                </div>
            </div>

            <div class="px-3.5 py-2.5">
                <div class="flex items-center justify-between gap-2">
                    {move || {
                        let is_renaming = path_stored.with_value(|p| {
                            ctx.with_value(|c| c.renaming_path.with(|rp| rp.as_deref() == Some(p.as_str())))
                        });
                        if is_renaming {
                            view! {
                                <input
                                    node_ref=rename_input_ref
                                    type="text"
                                    class="w-full h-6 px-1.5 rounded border border-accent bg-bg text-xs text-fg focus:outline-none"
                                    prop:value=move || ctx.with_value(|c| c.rename_draft.get())
                                    on:click=move |ev| ev.stop_propagation()
                                    on:input=move |ev| ctx.with_value(|c| c.rename_draft.set(event_target_value(&ev)))
                                    on:blur=move |_| ctx.with_value(|c| c.commit_rename())
                                    on:keydown=move |ev: web_sys::KeyboardEvent| {
                                        ev.stop_propagation();
                                        if ev.key() == "Enter" {
                                            ctx.with_value(|c| c.commit_rename());
                                        } else if ev.key() == "Escape" {
                                            ctx.with_value(|c| c.renaming_path.set(None));
                                        }
                                    }
                                />
                            }
                            .into_view()
                        } else {
                            view! {
                                <span
                                    class="text-xs font-medium text-fg truncate"
                                    on:dblclick=move |ev: web_sys::MouseEvent| {
                                        ev.stop_propagation();
                                        ctx.with_value(|c| {
                                            c.begin_rename(path_stored.get_value(), name_stored.get_value());
                                        });
                                    }
                                >
                                    {name_stored.get_value()}
                                </span>
                            }
                            .into_view()
                        }
                    }}
                    {is_open.then(|| view! {
                        <span class="w-1.5 h-1.5 rounded-full bg-accent shrink-0" title="Currently open"></span>
                    })}
                </div>
                <div class="mt-0.5 text-[11px] text-subtle tabular-nums truncate">
                    {meta_line}
                </div>
            </div>
        </div>
    }
}
