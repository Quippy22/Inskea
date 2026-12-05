use crate::canvas::CanvasMode;
use crate::edit_ops;
use crate::model::{ElementId, Scene};
use crate::ui::{icon, styles};
use leptos::*;
use std::rc::Rc;

pub fn group_section(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    canvas_mode: RwSignal<CanvasMode>,
    push_snapshot: Rc<dyn Fn()>,
    notifications: crate::ui::notify::Notifications,
) -> impl IntoView {
    let in_select = move || canvas_mode.get() == CanvasMode::Select;
    let is_group = Signal::derive(move || {
        if !in_select() {
            return false;
        }
        let ids = selected_ids.get();
        scene.with(|s| s.selection_is_group(&ids))
    });
    let can_group =
        Signal::derive(move || in_select() && selected_ids.get().len() >= 2 && !is_group.get());
    let member_count = Signal::derive(move || {
        let ids = selected_ids.get();
        scene.with(|s| {
            s.group_containing(*ids.first().unwrap_or(&0))
                .map_or(0, |g| g.members.len())
        })
    });
    let push_group = push_snapshot.clone();
    let push_ungroup = push_snapshot.clone();
    view! {
        <div class="shrink-0" class:hidden=move || !in_select()>
            <div class=styles::SETTINGS_LABEL class:mb-1=move || true>
                "Group"
            </div>
            <div class="flex items-center gap-1">
                <button
                    class=move || {
                        if is_group.get() { styles::BTN_ICON_ACTIVE } else { styles::BTN_ICON }
                    }
                    class:opacity-40=move || !can_group.get()
                    class:cursor-not-allowed=move || !can_group.get()
                    on:click=move |_| {
                        if edit_ops::group_selection(scene, selected_ids, &push_group) {
                            crate::ui::notify::info(notifications, "Grouped elements");
                        }
                    }
                    title="Group selection (Ctrl+G)"
                    aria-label="Group selection"
                >
                    {icon::group()}
                </button>
                <button
                    class=styles::BTN_ICON
                    class:opacity-40=move || !is_group.get()
                    class:cursor-not-allowed=move || !is_group.get()
                    on:click=move |_| {
                        if edit_ops::ungroup_selection(scene, selected_ids, &push_ungroup) {
                            crate::ui::notify::info(notifications, "Ungrouped elements");
                        }
                    }
                    title="Ungroup selection (Ctrl+Shift+G)"
                    aria-label="Ungroup selection"
                >
                    {icon::ungroup()}
                </button>
                <span
                    class="text-xs text-subtle tabular-nums ml-1"
                    class:hidden=move || !is_group.get()
                >
                    {move || {
                        if is_group.get() {
                            let n = member_count.get();
                            format!("{n} elements")
                        } else {
                            String::new()
                        }
                    }}
                </span>
            </div>
        </div>
    }
}
