use crate::canvas::CanvasMode;
use crate::edit_ops::{self, Clipboard, CopiedStyle};
use crate::model::{ElementId, Point, Scene};
use crate::ui::{icon, styles};
use leptos::*;
use std::rc::Rc;

#[allow(clippy::too_many_arguments)]
pub fn edit_section(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    clipboard: RwSignal<Clipboard>,
    style_clipboard: RwSignal<Option<CopiedStyle>>,
    defaults: crate::canvas::DefaultStyles,
    push_snapshot: Rc<dyn Fn()>,
    canvas_mode: RwSignal<CanvasMode>,
    cursor_world: RwSignal<Point>,
    notifications: crate::ui::notify::Notifications,
) -> impl IntoView {
    let push_dup = push_snapshot.clone();
    let push_paste = push_snapshot.clone();
    let push_paste_style = push_snapshot.clone();
    let push_flip_h = push_snapshot.clone();
    let push_flip_v = push_snapshot.clone();
    let push_lock = push_snapshot;
    let is_locked = Signal::derive(move || {
        selected_ids.with(|ids| {
            scene.with(|s| {
                !ids.is_empty()
                    && ids.iter().all(|&id| {
                        s.with_element(id, |el, _| el.data().locked)
                            .unwrap_or(false)
                    })
            })
        })
    });
    view! {
        <div class="shrink-0" class:hidden=move || canvas_mode.get() != CanvasMode::Select>
            <div class=styles::SETTINGS_LABEL class:mb-1=move || true>
                "Edit"
            </div>
            <div class="flex gap-1">
                <button
                    class=styles::BTN_LAYER
                    on:click=move |_| {
                        if edit_ops::copy_selection(scene, selected_ids, clipboard) {
                            crate::ui::notify::info(notifications, "Copied");
                        }
                    }
                    title="Copy selection (Ctrl+C)"
                >
                    {icon::copy()}
                </button>
                <button
                    class=styles::BTN_LAYER
                    on:click=move |_| {
                        if edit_ops::duplicate_selection(scene, selected_ids, &push_dup) {
                            crate::ui::notify::info(notifications, "Duplicated elements");
                        }
                    }
                    title="Duplicate selection (Ctrl+D)"
                >
                    {icon::duplicate()}
                </button>
                <button
                    class=styles::BTN_LAYER
                    on:click=move |_| {
                        let count_before = scene.with_untracked(|s| s.element_count());
                        edit_ops::paste_clipboard(
                            scene,
                            clipboard,
                            selected_ids,
                            &push_paste,
                            cursor_world,
                        );
                        if scene.with_untracked(|s| s.element_count()) > count_before {
                            crate::ui::notify::info(notifications, "Pasted");
                        }
                    }
                    title="Paste clipboard (Ctrl+V)"
                >
                    {icon::paste()}
                </button>
                <button
                    class=styles::BTN_LAYER
                    on:click=move |_| {
                        if edit_ops::copy_style(
                            scene,
                            selected_ids,
                            cursor_world.get_untracked(),
                            style_clipboard,
                            Some(defaults),
                        ) {
                            crate::ui::notify::info(notifications, "Copied style");
                        }
                    }
                    title="Copy style (Alt+C)"
                >
                    {icon::pipette()}
                </button>
                <button
                    class=styles::BTN_LAYER
                    class:opacity-40=move || style_clipboard.with(Option::is_none)
                    on:click=move |_| {
                        if edit_ops::paste_style(
                            scene,
                            selected_ids,
                            style_clipboard,
                            &push_paste_style,
                        ) {
                            crate::ui::notify::info(notifications, "Pasted style");
                        }
                    }
                    title="Paste style (Alt+V)"
                >
                    {icon::paintbrush()}
                </button>
                <button
                    class=styles::BTN_LAYER
                    on:click=move |_| {
                        if edit_ops::flip_selection(
                            scene,
                            selected_ids,
                            edit_ops::FlipAxis::Horizontal,
                            &push_flip_h,
                        ) {
                            crate::ui::notify::info(notifications, "Flipped horizontally");
                        }
                    }
                    title="Flip horizontal (Shift+H)"
                >
                    {icon::flip_horizontal()}
                </button>
                <button
                    class=styles::BTN_LAYER
                    on:click=move |_| {
                        if edit_ops::flip_selection(
                            scene,
                            selected_ids,
                            edit_ops::FlipAxis::Vertical,
                            &push_flip_v,
                        ) {
                            crate::ui::notify::info(notifications, "Flipped vertically");
                        }
                    }
                    title="Flip vertical (Shift+V)"
                >
                    {icon::flip_vertical()}
                </button>
                <button
                    class=move || {
                        if is_locked.get() {
                            styles::BTN_ICON_ACTIVE
                        } else {
                            styles::BTN_LAYER
                        }
                    }
                    on:click=move |_| {
                        if let Some(msg) = edit_ops::toggle_lock_selection(
                            scene,
                            selected_ids,
                            cursor_world.get_untracked(),
                            &push_lock,
                        ) {
                            crate::ui::notify::info(notifications, msg);
                        }
                    }
                    title="Lock / unlock selection (Ctrl+L)"
                >
                    {move || {
                        if is_locked.get() {
                            icon::lock_small().into_view()
                        } else {
                            icon::unlock_small().into_view()
                        }
                    }}
                </button>
            </div>
        </div>
    }
}
