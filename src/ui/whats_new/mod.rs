//! What's New modal dialog displaying the changelog and release highlights
//! embedded from `updates.md` at compile time.

mod markdown;
mod render;
#[cfg(test)]
mod tests;

use crate::ui::icon;
use crate::ui::styles;
use leptos::*;
use markdown::{parse_updates, ReleaseUpdate};
use render::{render_blocks, render_inlines};
use std::sync::OnceLock;

pub(super) const UPDATES_MD: &str = include_str!("../../../updates.md");

fn cached_updates() -> &'static [ReleaseUpdate] {
    static UPDATES: OnceLock<Vec<ReleaseUpdate>> = OnceLock::new();
    UPDATES.get_or_init(|| parse_updates(UPDATES_MD, env!("CARGO_PKG_VERSION")))
}

#[component]
fn VersionTile(release: ReleaseUpdate, is_latest: bool) -> impl IntoView {
    let expanded = create_rw_signal(is_latest);
    let version = release.version.clone();
    let date = release.date.clone();
    let is_current = release.is_current;
    let intro = release.intro.clone();
    let sections = release.sections.clone();

    let tile_class = move || {
        if expanded.get() {
            "rounded-lg border border-border bg-surface/35 overflow-hidden transition-colors"
        } else {
            "rounded-lg border border-border/80 bg-surface/20 hover:bg-surface/45 hover:border-subtle/70 overflow-hidden transition-colors"
        }
    };

    let arrow_class = move || {
        if expanded.get() {
            "text-subtle transition-transform duration-200 rotate-180 shrink-0"
        } else {
            "text-subtle transition-transform duration-200 rotate-0 shrink-0"
        }
    };

    view! {
        <div class=tile_class>
            <button
                type="button"
                class="w-full px-4 py-3 flex items-center justify-between gap-3 text-left transition-colors cursor-pointer select-none focus:outline-none focus-visible:ring-1 focus-visible:ring-accent/60"
                aria-expanded=move || expanded.get().to_string()
                on:click=move |_| expanded.update(|open| *open = !*open)
            >
                <div class="flex items-center gap-2 min-w-0">
                    <span class="font-mono font-semibold text-sm text-fg truncate">
                        {version}
                    </span>
                    {is_latest.then(|| view! {
                        <span class="px-1.5 py-0.5 rounded text-[10px] font-semibold bg-accent/15 text-accent uppercase tracking-wider shrink-0">
                            "Latest"
                        </span>
                    })}
                    {(!is_latest && is_current).then(|| view! {
                        <span class="px-1.5 py-0.5 rounded text-[10px] font-semibold bg-accent/15 text-accent uppercase tracking-wider shrink-0">
                            "Current"
                        </span>
                    })}
                    {move || {
                        if is_latest || expanded.get() {
                            date.as_ref().map(|d| view! {
                                <span class="text-[11px] text-subtle font-mono shrink-0">
                                    {d.clone()}
                                </span>
                            }).into_view()
                        } else {
                            view! {}.into_view()
                        }
                    }}
                </div>
                <span class=arrow_class>
                    {icon::chevron_down_md()}
                </span>
            </button>

            <Show when=move || expanded.get()>
                <div class="px-4 pb-4 pt-3 border-t border-border/60 space-y-4 select-text animate-section-in">
                    {(!intro.is_empty()).then(|| view! {
                        <div class="space-y-2">
                            {render_blocks(&intro)}
                        </div>
                    })}
                    {sections.iter().map(|sec| {
                        let title = sec.title.clone();
                        let blocks = sec.blocks.clone();
                        view! {
                            <div class="space-y-2">
                                <h3 class="text-xs font-semibold text-fg flex items-center gap-2">
                                    <span class="w-1.5 h-1.5 rounded-full bg-accent shrink-0"></span>
                                    <span>{render_inlines(&title)}</span>
                                </h3>
                                <div class="pl-3.5 space-y-2">
                                    {render_blocks(&blocks)}
                                </div>
                            </div>
                        }
                    }).collect::<Vec<_>>()}
                </div>
            </Show>
        </div>
    }
}

#[component]
pub fn WhatsNewModal(open: RwSignal<bool>) -> impl IntoView {
    let current_version = env!("CARGO_PKG_VERSION");
    let close = move || open.set(false);

    move || {
        if open.get() {
            let updates = cached_updates().to_vec();
            view! {
                <>
                    <div
                        class="fixed inset-0 z-[60] bg-black/50 backdrop-blur-sm animate-backdrop-in"
                        on:click=move |_| close()
                    ></div>
                    <div class="fixed inset-0 z-[61] grid place-items-center pointer-events-none p-4">
                        <div
                            class="relative pointer-events-auto rounded-xl bg-panel/95 backdrop-blur-md border border-border shadow-2xl max-w-2xl w-full max-h-[85vh] flex flex-col overflow-hidden select-none animate-panel-expand-y"
                            role="dialog"
                            aria-modal="true"
                            aria-label="What's New in Inskea"
                        >
                            // Header
                            <div class="px-6 pt-5 pb-4 border-b border-border flex items-center justify-between">
                                <div class="flex items-center gap-3">
                                    <div class="flex items-center justify-center w-8 h-8 rounded-lg bg-accent/15 text-accent">
                                        {icon::book_open()}
                                    </div>
                                    <div>
                                        <h2 class="text-base font-semibold text-fg">"What's New in Inskea"</h2>
                                        <div class="flex items-center gap-2 mt-0.5">
                                            <span class="text-xs text-subtle font-mono">
                                                {format!("v{}", current_version)}
                                            </span>
                                            <span class="px-1.5 py-0.5 rounded text-[10px] font-medium bg-accent/20 text-accent">
                                                "Current"
                                            </span>
                                        </div>
                                    </div>
                                </div>
                                <button
                                    class="text-subtle hover:text-fg p-1 rounded-md hover:bg-surface/50 transition-colors"
                                    on:click=move |_| close()
                                    title="Close"
                                >
                                    {icon::close()}
                                </button>
                            </div>

                            // Scrollable version tiles
                            <div class="p-5 overflow-y-auto space-y-2.5 flex-1">
                                {updates.into_iter().enumerate().map(|(idx, rel)| {
                                    let is_latest = idx == 0;
                                    view! { <VersionTile release=rel is_latest=is_latest /> }
                                }).collect::<Vec<_>>()}
                            </div>

                            // Footer
                            <div class="px-6 py-3 border-t border-border bg-surface/20 flex items-center justify-between">
                                <a
                                    href="https://github.com/Quippy22/Inskea/blob/main/updates.md"
                                    target="_blank"
                                    rel="noopener noreferrer"
                                    class="text-xs text-subtle hover:text-accent transition-colors flex items-center gap-1"
                                >
                                    <span>"Changelog on GitHub"</span>
                                </a>
                                <button
                                    class=styles::BTN_TEXT_ACTIVE
                                    on:click=move |_| close()
                                >
                                    "Got it"
                                </button>
                            </div>
                        </div>
                    </div>
                </>
            }
            .into_view()
        } else {
            view! {}.into_view()
        }
    }
}
