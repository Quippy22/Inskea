//! Leptos view rendering for parsed Markdown blocks and inline nodes.

use super::markdown::{InlineNode, MdBlock};
use leptos::*;

pub(super) fn render_inlines(nodes: &[InlineNode]) -> View {
    nodes
        .iter()
        .map(|node| match node {
            InlineNode::Text(s) => view! { <span>{s.clone()}</span> }.into_view(),
            InlineNode::Bold(inner) => view! {
                <strong class="font-semibold text-fg">{render_inlines(inner)}</strong>
            }
            .into_view(),
            InlineNode::Italic(inner) => view! {
                <em class="italic text-fg/90">{render_inlines(inner)}</em>
            }
            .into_view(),
            InlineNode::BoldItalic(inner) => view! {
                <strong class="font-semibold italic text-fg">{render_inlines(inner)}</strong>
            }
            .into_view(),
            InlineNode::Strike(inner) => view! {
                <del class="line-through text-subtle/75">{render_inlines(inner)}</del>
            }
            .into_view(),
            InlineNode::Code(code) => view! {
                <code class="px-1.5 py-0.5 rounded bg-bg/80 border border-border/50 font-mono text-[11px] text-accent">
                    {code.clone()}
                </code>
            }
            .into_view(),
            InlineNode::Link { label, url } => view! {
                <a
                    href=url.clone()
                    target="_blank"
                    rel="noopener noreferrer"
                    class="text-accent hover:underline underline-offset-2"
                >
                    {render_inlines(label)}
                </a>
            }
            .into_view(),
            InlineNode::LineBreak => view! { <br /> }.into_view(),
        })
        .collect::<Vec<_>>()
        .into_view()
}

/// Emphasize a short `Label: rest` lead-in on plain-text list items (common in
/// release notes) without altering the underlying Markdown AST.
fn render_list_item_inlines(nodes: &[InlineNode]) -> View {
    if let Some(InlineNode::Text(first)) = nodes.first() {
        if let Some(colon_idx) = first.find(": ") {
            let prefix = &first[..colon_idx];
            if !prefix.is_empty()
                && prefix.chars().count() <= 48
                && !prefix.contains("://")
                && !prefix.contains(". ")
            {
                let label = format!("{prefix}:");
                let remainder = first[colon_idx + 1..].to_string();
                let mut rest_nodes = Vec::with_capacity(nodes.len());
                if !remainder.is_empty() {
                    rest_nodes.push(InlineNode::Text(remainder));
                }
                rest_nodes.extend(nodes[1..].iter().cloned());
                return view! {
                    <span>
                        <span class="font-medium text-fg">{label}</span>
                        {render_inlines(&rest_nodes)}
                    </span>
                }
                .into_view();
            }
        }
    }
    render_inlines(nodes)
}

pub(super) fn render_blocks(blocks: &[MdBlock]) -> View {
    blocks
        .iter()
        .map(|block| match block {
            MdBlock::Subheading { level, inlines } => {
                let class = if *level <= 4 {
                    "text-[11px] font-semibold uppercase tracking-wider text-fg/90 pt-1"
                } else {
                    "text-xs font-medium text-fg/85 pt-0.5"
                };
                view! { <h4 class=class>{render_inlines(inlines)}</h4> }.into_view()
            }
            MdBlock::Paragraph(inlines) => view! {
                <p class="text-xs text-subtle leading-relaxed">
                    {render_inlines(inlines)}
                </p>
            }
            .into_view(),
            MdBlock::List {
                ordered,
                start,
                items,
            } => {
                let ordered = *ordered;
                let start = *start;
                let item_views = items
                    .iter()
                    .enumerate()
                    .map(|(idx, item)| {
                        let marker = if let Some(checked) = item.checked {
                            if checked {
                                view! {
                                    <span class="mt-0.5 inline-flex items-center justify-center w-3.5 h-3.5 rounded border border-accent bg-accent/20 text-accent text-[9px] font-bold shrink-0">
                                        "✓"
                                    </span>
                                }
                                .into_view()
                            } else {
                                view! {
                                    <span class="mt-0.5 inline-flex items-center justify-center w-3.5 h-3.5 rounded border border-border bg-bg/50 shrink-0"></span>
                                }
                                .into_view()
                            }
                        } else if ordered {
                            view! {
                                <span class="text-[11px] font-mono text-accent/85 tabular-nums shrink-0 min-w-[1.25rem]">
                                    {format!("{}.", start + idx)}
                                </span>
                            }
                            .into_view()
                        } else {
                            view! {
                                <span class="mt-[0.52em] w-1 h-1 rounded-full bg-subtle/80 shrink-0"></span>
                            }
                            .into_view()
                        };

                        let has_text = !item.inlines.is_empty();
                        let has_children = !item.children.is_empty();

                        view! {
                            <li class="flex items-start gap-2 text-xs text-subtle leading-relaxed">
                                {marker}
                                <div class="min-w-0 flex-1 space-y-1.5">
                                    {has_text.then(|| render_list_item_inlines(&item.inlines))}
                                    {has_children.then(|| render_blocks(&item.children))}
                                </div>
                            </li>
                        }
                    })
                    .collect::<Vec<_>>();

                if ordered {
                    view! { <ol class="space-y-1.5">{item_views}</ol> }.into_view()
                } else {
                    view! { <ul class="space-y-1.5">{item_views}</ul> }.into_view()
                }
            }
            MdBlock::Blockquote(inner) => view! {
                <blockquote class="border-l-2 border-accent/50 pl-3 py-1 space-y-1.5 bg-surface/35 rounded-r-md pr-3">
                    {render_blocks(inner)}
                </blockquote>
            }
            .into_view(),
            MdBlock::CodeBlock { language, code } => {
                let lang = language.clone();
                let code = code.clone();
                view! {
                    <div class="rounded-md border border-border/70 bg-bg/75 overflow-hidden">
                        {lang.map(|l| view! {
                            <div class="px-3 py-1 border-b border-border/50 text-[10px] font-mono uppercase tracking-wider text-subtle bg-surface/30">
                                {l}
                            </div>
                        })}
                        <pre class="px-3 py-2 overflow-x-auto font-mono text-[11px] leading-relaxed text-fg">
                            <code>{code}</code>
                        </pre>
                    </div>
                }
                .into_view()
            }
            MdBlock::ThematicBreak => view! {
                <hr class="border-border/60 my-2" />
            }
            .into_view(),
        })
        .collect::<Vec<_>>()
        .into_view()
}
