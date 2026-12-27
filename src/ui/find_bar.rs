use leptos::{ev, *};

use crate::canvas::{CanvasMode, Viewport};
use crate::model::{Bounds, Element, ElementId, Rect, Scene};
use crate::ui::{icon, styles};
use crate::util::window_size;

#[derive(Clone, Debug, PartialEq)]
pub struct SearchMatch {
    pub id: ElementId,
    pub bounds: Rect,
}

/// Collect all elements in `scene` whose text, title, or embedded label
/// contains `query` (case-insensitive).
pub fn find_text_matches(scene: &Scene, query: &str) -> Vec<SearchMatch> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    scene.for_each_element(|el| {
        let mut haystacks: Vec<&str> = Vec::new();
        match el {
            Element::Text(t) => haystacks.push(t.wrapped.raw.as_str()),
            Element::Frame(f) => haystacks.push(f.name.as_str()),
            Element::Chart(c) => {
                haystacks.push(c.title.as_str());
                for item in &c.items {
                    haystacks.push(item.label.as_str());
                }
            }
            _ => {}
        }
        if let Some(label) = el.data().embedded_text.as_ref() {
            haystacks.push(label.wrapped.raw.as_str());
        }
        if haystacks
            .into_iter()
            .any(|text| !text.is_empty() && text.to_lowercase().contains(&needle))
        {
            matches.push(SearchMatch {
                id: el.id(),
                bounds: el.bounds(),
            });
        }
    });
    matches
}

fn focus_input(input_ref: NodeRef<leptos::html::Input>) {
    fn try_focus(input_ref: NodeRef<leptos::html::Input>, mut attempts: u32) {
        if let Some(el) = input_ref.get_untracked() {
            let _ = el.focus();
            el.select();
        } else if attempts < 10 {
            attempts += 1;
            leptos::leptos_dom::helpers::request_animation_frame(move || {
                try_focus(input_ref, attempts);
            });
        }
    }
    leptos::leptos_dom::helpers::request_animation_frame(move || try_focus(input_ref, 0));
}

#[component]
pub fn CanvasFindBar(
    open: RwSignal<bool>,
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    viewport: RwSignal<Viewport>,
    canvas_mode: RwSignal<CanvasMode>,
) -> impl IntoView {
    let query = create_rw_signal(String::new());
    let current_idx = create_rw_signal(0usize);
    let input_ref = create_node_ref::<leptos::html::Input>();

    create_effect(move |_| {
        if open.get() {
            focus_input(input_ref);
        }
    });

    let matches = create_memo(move |_| {
        if !open.get() {
            return Vec::new();
        }
        let q = query.get();
        scene.with(|sc| find_text_matches(sc, &q))
    });

    let focus_match = move |idx: usize| {
        let target = matches.with_untracked(|list| list.get(idx).cloned());
        let Some(m) = target else {
            return;
        };
        let center = m.bounds.center();
        let screen = window_size();
        viewport.update(|vp| {
            let visible = vp.visible_rect(screen);
            if m.bounds.w > visible.w * 0.85 || m.bounds.h > visible.h * 0.85 {
                vp.fit_rect(m.bounds, screen, 96.0, 0.1, 2.0);
            } else {
                vp.offset_x = center.x;
                vp.offset_y = center.y;
                if vp.zoom < 0.75 {
                    vp.zoom = 1.0;
                }
            }
        });
        selected_ids.set(vec![m.id]);
        canvas_mode.set(CanvasMode::Select);
    };

    create_effect(move |_| {
        let list = matches.get();
        if list.is_empty() {
            current_idx.set(0);
        } else {
            let idx = current_idx.get_untracked().min(list.len() - 1);
            current_idx.set(idx);
            focus_match(idx);
        }
    });

    let step = move |delta: isize| {
        let len = matches.with_untracked(Vec::len);
        if len == 0 {
            return;
        }
        let next = (current_idx.get_untracked() as isize + delta).rem_euclid(len as isize) as usize;
        current_idx.set(next);
        focus_match(next);
    };

    let on_keydown = move |ev: ev::KeyboardEvent| match ev.key().as_str() {
        "Enter" => {
            ev.prevent_default();
            if ev.shift_key() {
                step(-1);
            } else {
                step(1);
            }
        }
        "ArrowDown" => {
            ev.prevent_default();
            step(1);
        }
        "ArrowUp" => {
            ev.prevent_default();
            step(-1);
        }
        "Escape" => {
            ev.prevent_default();
            open.set(false);
        }
        _ => {}
    };

    view! {
        <Show when=move || open.get()>
            <div class="fixed top-16 left-1/2 -translate-x-1/2 z-[60] pointer-events-auto animate-section-in">
                <div
                    class=format!(
                        "{} flex items-center gap-2 px-3 py-1.5 w-80 max-w-[calc(100vw-2rem)]",
                        styles::PANEL
                    )
                    role="search"
                    aria-label="Find text on canvas"
                >
                    <span class="text-subtle shrink-0">{icon::search_small()}</span>
                    <input
                        node_ref=input_ref
                        type="text"
                        placeholder="Find text on canvas…"
                        class="w-full bg-transparent text-xs text-fg placeholder:text-subtle/75 focus:outline-none"
                        prop:value=move || query.get()
                        on:input=move |ev| {
                            query.set(event_target_value(&ev));
                            current_idx.set(0);
                        }
                        on:keydown=on_keydown
                    />
                    <span class="text-[11px] font-mono tabular-nums text-subtle shrink-0">
                        {move || {
                            let len = matches.with(Vec::len);
                            if len == 0 {
                                if query.with(|q| q.trim().is_empty()) {
                                    String::new()
                                } else {
                                    "0 / 0".to_string()
                                }
                            } else {
                                format!("{} / {}", current_idx.get() + 1, len)
                            }
                        }}
                    </span>
                    <button
                        type="button"
                        class="flex items-center justify-center w-6 h-6 rounded text-subtle hover:text-fg hover:bg-surface/60 transition-colors"
                        title="Previous match (Shift+Enter)"
                        on:click=move |_| step(-1)
                    >
                        {icon::chevron_up()}
                    </button>
                    <button
                        type="button"
                        class="flex items-center justify-center w-6 h-6 rounded text-subtle hover:text-fg hover:bg-surface/60 transition-colors"
                        title="Next match (Enter)"
                        on:click=move |_| step(1)
                    >
                        {icon::chevron_down()}
                    </button>
                    <button
                        type="button"
                        class="flex items-center justify-center w-6 h-6 rounded text-subtle hover:text-fg hover:bg-surface/60 transition-colors"
                        title="Close (Esc)"
                        on:click=move |_| open.set(false)
                    >
                        {icon::close_small()}
                    </button>
                </div>
            </div>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::find_text_matches;
    use crate::model::elements::text::{EmbeddedText, WrappedText};
    use crate::model::{
        Color, Connector, ConnectorVariant, Element, ElementData, Frame, Point, Rectangle, Scene,
        Text, TextAlign,
    };

    #[test]
    fn finds_text_across_text_elements_frames_and_embedded_labels() {
        let mut s = Scene::new();

        let mut td = ElementData::new(0);
        td.world_point = Point::new(0.0, 0.0);
        let id_text = s.add_element(
            Text {
                data: td,
                wrapped: WrappedText::new("API Gateway"),
                align: TextAlign::Left,
            }
            .into(),
        );

        let mut rd = ElementData::new(0);
        rd.world_point = Point::new(200.0, 0.0);
        let mut label = EmbeddedText::new(Color::new(Color::WHITE), 16.0, 100.0, 100.0);
        label.wrapped.set_raw("Auth API");
        rd.embedded_text = Some(Box::new(label));
        let id_rect = s.add_element(Element::Rectangle(Rectangle { data: rd }));

        let mut conn = Connector::new(
            Point::new(0.0, 100.0),
            Point::new(200.0, 100.0),
            Color::new(Color::WHITE),
            ConnectorVariant::Direct,
        );
        let mut clabel = EmbeddedText::new(Color::new(Color::WHITE), 14.0, 200.0, 200.0);
        clabel.wrapped.set_raw("REST api call");
        conn.data.embedded_text = Some(Box::new(clabel));
        let id_conn = s.add_element(conn.into());

        let mut frame_data = ElementData::new(0);
        frame_data.world_point = Point::new(400.0, 0.0);
        frame_data.width = 300.0;
        frame_data.height = 200.0;
        let frame = Frame {
            data: frame_data,
            name: "Database API".to_string(),
            preset: crate::model::FramePreset::Freehand,
            orientation: crate::model::FrameOrientation::Landscape,
            frame_order: 0,
        };
        let id_frame = s.add_element(frame.into());

        let found: Vec<_> = find_text_matches(&s, "api")
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(found, vec![id_text, id_rect, id_conn, id_frame]);
        assert!(find_text_matches(&s, "nonexistent").is_empty());
        assert!(find_text_matches(&s, "   ").is_empty());
    }
}
