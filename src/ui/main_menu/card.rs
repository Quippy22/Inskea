//! Single canvas preview card in the Main Menu grid.

use super::context::MainMenuContext;
use super::data::{format_file_size, format_relative_time, CardContextMenu};
use crate::ui::icon;
use leptos::*;
use std::rc::Rc;
use wasm_bindgen::JsCast;

#[derive(Clone, Eq)]
enum ThumbState {
    Ready(Rc<str>),
    Empty,
    Loading,
}

impl PartialEq for ThumbState {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Ready(a), Self::Ready(b)) => Rc::ptr_eq(a, b) || a == b,
            (Self::Empty, Self::Empty) | (Self::Loading, Self::Loading) => true,
            _ => false,
        }
    }
}

#[component]
pub(super) fn CanvasCard(
    path: String,
    now_ms: Memo<u64>,
    rename_input_ref: NodeRef<leptos::html::Input>,
    ctx: StoredValue<MainMenuContext>,
) -> impl IntoView {
    let entries = ctx.with_value(|c| c.entries);
    let thumbnails = ctx.with_value(|c| c.thumbnails);
    let failed_thumbs = ctx.with_value(|c| c.failed_thumbs);
    let selected_path = ctx.with_value(|c| c.selected_path);
    let saved_path = ctx.with_value(|c| c.doc.saved_path);

    let path_stored = store_value(path);

    let card_entry = create_memo(move |_| {
        path_stored.with_value(|p| {
            entries.with(|list| {
                list.iter()
                    .enumerate()
                    .find(|(_, c)| c.path == *p)
                    .map(|(i, c)| (i, c.clone()))
            })
        })
    });

    let is_open = create_memo(move |_| {
        path_stored.with_value(|p| saved_path.with(|sp| sp.as_deref() == Some(p.as_str())))
    });

    let is_selected = create_memo(move |_| {
        path_stored.with_value(|p| selected_path.with(|sel| sel.as_deref() == Some(p.as_str())))
    });

    let is_renaming = create_memo(move |_| {
        path_stored.with_value(|p| {
            ctx.with_value(|c| c.renaming_path.with(|rp| rp.as_deref() == Some(p.as_str())))
        })
    });

    let pinned = create_memo(move |_| {
        card_entry.with(|entry| entry.as_ref().is_some_and(|(_, c)| c.pinned))
    });

    let card_name = create_memo(move |_| {
        card_entry.with(|entry| {
            entry
                .as_ref()
                .map(|(_, c)| c.name.clone())
                .unwrap_or_default()
        })
    });

    let quick_badge = create_memo(move |_| {
        card_entry.with(|entry| {
            entry
                .as_ref()
                .and_then(|(idx, _)| (*idx < 3).then(|| format!("Ctrl+{}", idx + 1)))
        })
    });

    let meta_line = create_memo(move |_| {
        let now = now_ms.get();
        card_entry.with(|entry| {
            entry
                .as_ref()
                .map(|(_, card)| {
                    let ts = card.last_opened_ms.unwrap_or(0).max(card.modified_ms);
                    format!(
                        "{} {} · {} · {}",
                        card.element_count,
                        if card.element_count == 1 {
                            "item"
                        } else {
                            "items"
                        },
                        format_file_size(card.size_bytes),
                        format_relative_time(ts, now),
                    )
                })
                .unwrap_or_default()
        })
    });

    // Per-card thumbnail memo so streaming thumbnail updates only re-render the affected card.
    let thumb_state = create_memo(move |_| {
        if let Some(url) = path_stored.with_value(|p| thumbnails.with(|m| m.get(p).cloned())) {
            return ThumbState::Ready(url);
        }
        let empty =
            card_entry.with(|entry| entry.as_ref().is_some_and(|(_, c)| c.element_count == 0));
        if empty || path_stored.with_value(|p| failed_thumbs.with(|s| s.contains(p))) {
            ThumbState::Empty
        } else {
            ThumbState::Loading
        }
    });

    let open_context_menu = move |x: f64, y: f64| {
        let Some((_, card)) = card_entry.get_untracked() else {
            return;
        };
        ctx.with_value(|c| {
            c.menu.set(Some(CardContextMenu {
                path: path_stored.get_value(),
                name: card.name,
                pinned: card.pinned,
                has_custom_preview: card.custom_preview_path.is_some(),
                x,
                y,
            }));
        });
    };

    let card_border = move || {
        if is_selected.get() {
            "group relative rounded-lg border border-accent ring-2 ring-accent/40 bg-panel/80 overflow-hidden transition-colors cursor-pointer"
        } else if is_open.get() {
            "group relative rounded-lg border border-accent/60 bg-panel/60 hover:bg-panel/90 overflow-hidden transition-colors cursor-pointer"
        } else {
            "group relative rounded-lg border border-border/80 bg-panel/45 hover:border-subtle hover:bg-panel/80 overflow-hidden transition-colors cursor-pointer"
        }
    };

    view! {
        <div
            class=card_border
            on:click=move |_| {
                if !is_renaming.get_untracked() {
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
                {move || match thumb_state.get() {
                    ThumbState::Ready(url) => view! {
                        <img
                            src=url.as_ref().to_owned()
                            alt=""
                            class="w-full h-full object-contain"
                            draggable="false"
                        />
                    }
                    .into_view(),
                    ThumbState::Empty => view! {
                        <div class="w-16 h-10 rounded border border-dashed border-border/80"></div>
                    }
                    .into_view(),
                    ThumbState::Loading => view! {
                        <span class="text-[11px] text-subtle">"Rendering…"</span>
                    }
                    .into_view(),
                }}

                {move || {
                    quick_badge.get().map(|b| view! {
                        <span class="absolute top-2 left-2 px-1.5 py-0.5 rounded bg-bg/75 backdrop-blur-sm border border-border/70 font-mono text-[10px] text-subtle">
                            {b}
                        </span>
                    })
                }}

                <div class="absolute top-2 right-2 flex items-center gap-1">
                    <button
                        type="button"
                        class=move || {
                            if pinned.get() {
                                "p-1.5 rounded-md bg-bg/80 backdrop-blur-sm text-accent border border-accent/40 transition-opacity"
                            } else {
                                "p-1.5 rounded-md bg-bg/80 backdrop-blur-sm text-subtle hover:text-fg border border-border/70 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 transition-opacity"
                            }
                        }
                        title=move || if pinned.get() { "Unpin" } else { "Pin" }
                        on:click=move |ev: web_sys::MouseEvent| {
                            ev.stop_propagation();
                            ctx.with_value(|c| c.toggle_pin(path_stored.get_value(), pinned.get_untracked()));
                        }
                    >
                        {move || icon::pin_small(pinned.get())}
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
                        if is_renaming.get() {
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
                                            c.begin_rename(path_stored.get_value(), card_name.get_untracked());
                                        });
                                    }
                                >
                                    {move || card_name.get()}
                                </span>
                            }
                            .into_view()
                        }
                    }}
                    <Show when=move || is_open.get()>
                        <span class="w-1.5 h-1.5 rounded-full bg-accent shrink-0" title="Currently open"></span>
                    </Show>
                </div>
                <div class="mt-0.5 text-[11px] text-subtle tabular-nums truncate">
                    {move || meta_line.get()}
                </div>
            </div>
        </div>
    }
}
