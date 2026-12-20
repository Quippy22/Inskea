use crate::hotkeys::{
    is_button_target, is_text_input, EDIT_SHORTCUTS, FILE_SHORTCUTS, MAIN_MENU_SHORTCUTS,
    MODE_SHORTCUTS, TOOL_SHORTCUTS,
};
use crate::tauri_bridge;
use crate::ui::icon;
use leptos::ev;
use leptos::*;

#[derive(Clone, Copy)]
struct ShortcutCategory {
    title: &'static str,
    rows: &'static [(&'static str, &'static str)],
}

fn shortcut_categories(is_tauri: bool) -> Vec<ShortcutCategory> {
    let mut categories = vec![
        ShortcutCategory {
            title: "Shapes",
            rows: TOOL_SHORTCUTS,
        },
        ShortcutCategory {
            title: "Modes",
            rows: MODE_SHORTCUTS,
        },
        ShortcutCategory {
            title: "File",
            rows: FILE_SHORTCUTS,
        },
        ShortcutCategory {
            title: "Edit",
            rows: EDIT_SHORTCUTS,
        },
    ];
    if is_tauri {
        categories.push(ShortcutCategory {
            title: "Main Menu",
            rows: MAIN_MENU_SHORTCUTS,
        });
    }
    categories
}

fn filter_categories(
    categories: &[ShortcutCategory],
    query: &str,
) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(str::to_lowercase)
        .filter(|t| !t.is_empty())
        .collect();

    if tokens.is_empty() {
        return categories
            .iter()
            .map(|cat| (cat.title, cat.rows.to_vec()))
            .collect();
    }

    categories
        .iter()
        .filter_map(|cat| {
            let title_lower = cat.title.to_lowercase();
            let matching_rows: Vec<(&'static str, &'static str)> = cat
                .rows
                .iter()
                .copied()
                .filter(|(key, desc)| {
                    let key_lower = key.to_lowercase();
                    let desc_lower = desc.to_lowercase();
                    tokens.iter().all(|token| {
                        title_lower.contains(token)
                            || key_lower.contains(token)
                            || desc_lower.contains(token)
                    })
                })
                .collect();
            (!matching_rows.is_empty()).then_some((cat.title, matching_rows))
        })
        .collect()
}

fn is_type_to_search_key(key: &str, has_query: bool) -> bool {
    let mut chars = key.chars();
    let Some(ch) = chars.next() else {
        return false;
    };
    if chars.next().is_some() || ch.is_control() || key == "?" {
        return false;
    }
    has_query || !ch.is_whitespace()
}

fn focus_input_end(input_ref: NodeRef<leptos::html::Input>) {
    fn try_focus(input_ref: NodeRef<leptos::html::Input>, mut attempts: u32) {
        if let Some(el) = input_ref.get_untracked() {
            let _ = el.focus();
            let len = el.value().encode_utf16().count() as u32;
            let _ = el.set_selection_range(len, len);
        } else if attempts < 10 {
            attempts += 1;
            leptos::leptos_dom::helpers::request_animation_frame(move || {
                try_focus(input_ref, attempts);
            });
        }
    }
    leptos::leptos_dom::helpers::request_animation_frame(move || try_focus(input_ref, 0));
}

fn shortcut_section(title: &'static str, rows: Vec<(&'static str, &'static str)>) -> View {
    view! {
        <section>
            <h3 class="text-[11px] font-semibold text-subtle uppercase tracking-wider mb-1.5 px-1">
                {title}
            </h3>
            <div class="divide-y divide-border/40 rounded-lg border border-border/60 bg-surface/25 overflow-hidden">
                {rows
                    .into_iter()
                    .map(|(key, desc)| {
                        view! {
                            <div class="flex items-center justify-between gap-4 px-3 py-1.5 text-sm hover:bg-surface/40 transition-colors">
                                <span class="text-fg min-w-0">{desc}</span>
                                <kbd class="font-mono text-xs text-accent bg-panel/80 border border-border/70 rounded px-1.5 py-0.5 whitespace-nowrap shrink-0">
                                    {key}
                                </kbd>
                            </div>
                        }
                    })
                    .collect::<Vec<_>>()}
            </div>
        </section>
    }
    .into_view()
}

#[component]
pub fn ShortcutsModal(shortcuts_open: RwSignal<bool>) -> impl IntoView {
    let is_tauri = tauri_bridge::is_tauri();
    let search_query = create_rw_signal(String::new());
    let search_input_ref: NodeRef<leptos::html::Input> = create_node_ref();

    create_effect(move |_| {
        if !shortcuts_open.get() {
            search_query.set(String::new());
        }
    });

    let _ = window_event_listener(ev::keydown, move |ev: ev::KeyboardEvent| {
        if !shortcuts_open.get_untracked() {
            return;
        }
        if ev.ctrl_key() || ev.alt_key() || ev.meta_key() || ev.is_composing() {
            return;
        }
        if ev.target().is_some_and(|t| is_text_input(&t)) {
            return;
        }
        let key = ev.key();
        let has_query = !search_query.with_untracked(String::is_empty);
        if key == "Backspace" && has_query {
            ev.prevent_default();
            let mut still_non_empty = false;
            search_query.update(|q| {
                q.pop();
                still_non_empty = !q.is_empty();
            });
            if still_non_empty {
                focus_input_end(search_input_ref);
            }
            return;
        }
        if key == " " && ev.target().is_some_and(|t| is_button_target(&t)) {
            return;
        }
        if is_type_to_search_key(&key, has_query) {
            ev.prevent_default();
            search_query.update(|q| q.push_str(&key));
            focus_input_end(search_input_ref);
        }
    });

    let categories = shortcut_categories(is_tauri);
    let close = move || shortcuts_open.set(false);

    move || {
        if !shortcuts_open.get() {
            return view! {}.into_view();
        }
        let categories = categories.clone();
        view! {
            <>
                <div
                    class="fixed inset-0 z-[60] bg-black/50 backdrop-blur-sm animate-backdrop-in"
                    on:click=move |_| close()
                ></div>
                <div class="fixed inset-0 z-[61] grid place-items-center pointer-events-none p-4">
                    <div
                        class="relative pointer-events-auto rounded-xl bg-panel/95 backdrop-blur-md border border-border shadow-2xl max-w-[37rem] w-full max-h-[min(39rem,80vh)] flex flex-col overflow-hidden select-none animate-panel-expand-y"
                        role="dialog"
                        aria-modal="true"
                        aria-label="Keyboard Shortcuts"
                    >
                        <div class="px-5 pt-4 pb-3 border-b border-border/70 flex items-center justify-between gap-3 shrink-0">
                            <h2 class="text-base font-semibold text-fg">"Keyboard Shortcuts"</h2>
                            <div class="flex items-center gap-2 shrink-0">
                                <Show when=move || search_query.with(String::is_empty)>
                                    <span class="text-[11px] text-subtle hidden sm:inline">
                                        "Type to search"
                                    </span>
                                </Show>
                                <button
                                    type="button"
                                    class="flex items-center justify-center h-7 w-7 rounded-md text-subtle hover:text-fg hover:bg-surface/50 transition-colors"
                                    on:click=move |_| close()
                                    title="Close (Esc)"
                                >
                                    {icon::close()}
                                </button>
                            </div>
                        </div>

                        <Show when=move || !search_query.get().is_empty()>
                            <div class="px-5 py-2.5 border-b border-border/60 bg-surface/30 shrink-0">
                                <div class="relative flex items-center">
                                    <span class="pointer-events-none absolute left-2.5 text-subtle">
                                        {icon::search_small()}
                                    </span>
                                    <input
                                        node_ref=search_input_ref
                                        type="text"
                                        placeholder="Search shortcuts…"
                                        class="h-8 w-full pl-8 pr-7 rounded-md border border-border bg-bg/60 text-xs text-fg placeholder:text-subtle focus:outline-none focus:border-accent/60 transition-colors"
                                        prop:value=move || search_query.get()
                                        on:input=move |ev| search_query.set(event_target_value(&ev))
                                        on:keydown=move |ev: web_sys::KeyboardEvent| {
                                            if ev.key() == "Escape" {
                                                ev.stop_propagation();
                                                ev.prevent_default();
                                                search_query.set(String::new());
                                            }
                                        }
                                    />
                                    <button
                                        type="button"
                                        class="absolute right-1.5 flex items-center justify-center w-5 h-5 rounded text-subtle hover:text-fg transition-colors"
                                        title="Clear search (Esc)"
                                        on:click=move |_| search_query.set(String::new())
                                    >
                                        <span class="scale-75 flex">{icon::close()}</span>
                                    </button>
                                </div>
                            </div>
                        </Show>

                        <div class="flex-1 overflow-y-auto px-5 py-3.5 space-y-4">
                            {move || {
                                let filtered = filter_categories(&categories, &search_query.get());
                                if filtered.is_empty() {
                                    view! {
                                        <div class="py-12 text-center space-y-2">
                                            <p class="text-sm text-fg">"No matching shortcuts"</p>
                                            <button
                                                type="button"
                                                class="text-xs text-accent hover:underline"
                                                on:click=move |_| search_query.set(String::new())
                                            >
                                                "Clear search"
                                            </button>
                                        </div>
                                    }
                                    .into_view()
                                } else {
                                    filtered
                                        .into_iter()
                                        .map(|(title, rows)| shortcut_section(title, rows))
                                        .collect::<Vec<_>>()
                                        .into_view()
                                }
                            }}
                        </div>
                    </div>
                </div>
            </>
        }
        .into_view()
    }
}

#[cfg(test)]
mod tests {
    use super::{filter_categories, is_type_to_search_key, shortcut_categories};

    #[test]
    fn empty_query_preserves_all_categories() {
        let cats = shortcut_categories(true);
        let filtered = filter_categories(&cats, "   ");
        assert_eq!(filtered.len(), 5);
        assert_eq!(filtered[0].0, "Shapes");
        assert_eq!(filtered[4].0, "Main Menu");

        let web_cats = shortcut_categories(false);
        assert_eq!(web_cats.len(), 4);
    }

    #[test]
    fn filters_by_description_key_and_category() {
        let cats = shortcut_categories(false);
        let by_desc = filter_categories(&cats, "undo");
        assert_eq!(by_desc.len(), 1);
        assert_eq!(by_desc[0].0, "File");
        assert_eq!(by_desc[0].1, vec![("Ctrl+Z", "Undo")]);

        let by_cat = filter_categories(&cats, "shapes");
        assert_eq!(by_cat.len(), 1);
        assert_eq!(by_cat[0].0, "Shapes");
        assert_eq!(by_cat[0].1.len(), cats[0].rows.len());

        let multi_token = filter_categories(&cats, "edit group");
        assert_eq!(multi_token.len(), 1);
        assert_eq!(
            multi_token[0].1,
            vec![("Ctrl+G", "Group"), ("Ctrl+Shift+G", "Ungroup")]
        );

        assert!(filter_categories(&cats, "nonexistent-shortcut").is_empty());
    }

    #[test]
    fn type_to_search_accepts_printable_keys_only() {
        assert!(is_type_to_search_key("a", false));
        assert!(is_type_to_search_key("/", false));
        assert!(!is_type_to_search_key(" ", false));
        assert!(is_type_to_search_key(" ", true));
        assert!(!is_type_to_search_key("?", false));
        assert!(!is_type_to_search_key("?", true));
        assert!(!is_type_to_search_key("Escape", false));
        assert!(!is_type_to_search_key("Shift", false));
        assert!(!is_type_to_search_key("\n", true));
    }
}
