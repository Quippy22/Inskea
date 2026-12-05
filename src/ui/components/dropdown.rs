use crate::ui::styles;
use leptos::*;
use std::rc::Rc;

/// A single item inside a [`Dropdown`].
#[derive(Clone)]
pub enum DropdownItem {
    /// Clickable row with a label.
    Action {
        label: &'static str,
        on_click: Rc<dyn Fn()>,
    },
    /// Non-clickable header label (e.g. "PNG", "SVG").
    Header { label: &'static str },
    /// Horizontal separator line.
    Separator,
}

/// A submenu panel rendered adjacent to its trigger row (`left: 100%` by default,
/// or `right: 100%` when `open_left` is `true`, such as when the toolbar is docked
/// on the right edge). The parent is responsible for showing/hiding via `show` and
/// feeding back mouse-enter/leave state so the panel stays open while hovered.
#[component]
pub fn Dropdown(
    /// When `true` the panel is rendered.
    show: Signal<bool>,
    /// Called when the pointer enters the panel.
    on_mouseenter: Rc<dyn Fn()>,
    /// Called when the pointer leaves the panel.
    on_mouseleave: Rc<dyn Fn()>,
    /// Items to render inside the panel.
    items: Vec<DropdownItem>,
    /// Open the fly-out panel to the left of the trigger row instead of the right.
    #[prop(default = Signal::derive(|| false))]
    open_left: Signal<bool>,
) -> impl IntoView {
    move || {
        if !show.get() {
            return view! {}.into_view();
        }

        let me = on_mouseenter.clone();
        let ml = on_mouseleave.clone();
        let placement = move || {
            if open_left.get() {
                "right: 100%; left: auto; top: -4px;"
            } else {
                "left: 100%; right: auto; top: -4px;"
            }
        };

        view! {
            <div
                class=styles::MENU_DROPDOWN
                style=placement
                on:mouseenter=move |_| me()
                on:mouseleave=move |_| ml()
            >
                {items
                    .iter()
                    .map(|item| {
                        match item {
                            DropdownItem::Action { label, on_click } => {
                                let cb = on_click.clone();
                                view! {
                                    <button class=styles::MENU_ITEM on:click=move |_| (cb)()>
                                        {*label}
                                    </button>
                                }
                                    .into_view()
                            }
                            DropdownItem::Header { label } => {
                                view! {
                                    <span class="block px-4 py-1 text-xs text-subtle">
                                        {*label}
                                    </span>
                                }
                                    .into_view()
                            }
                            DropdownItem::Separator => {
                                view! { <div class="h-px bg-border my-1"></div> }.into_view()
                            }
                        }
                    })
                    .collect_view()}
            </div>
        }
        .into_view()
    }
}
