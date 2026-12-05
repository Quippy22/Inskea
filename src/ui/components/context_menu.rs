use leptos::*;

/// Compute viewport-clamped `(left, top)` coordinates for a fixed context menu
/// so it stays within the visible window bounds with an 8px margin.
pub fn clamp_context_menu_pos(
    x: f64,
    y: f64,
    win_w: f64,
    win_h: f64,
    est_width: f64,
    est_height: f64,
) -> (f64, f64) {
    let left = x.min(win_w - est_width).max(8.0);
    let top = y.min(win_h - est_height).max(8.0);
    (left, top)
}

/// Fixed-position context menu overlay with a transparent dismiss backdrop and
/// viewport-clamped positioning.
#[component]
pub fn ContextMenuOverlay(
    x: f64,
    y: f64,
    est_width: f64,
    est_height: f64,
    on_close: Callback<()>,
    #[prop(default = "z-[70]")] backdrop_z: &'static str,
    #[prop(default = "z-[71]")] menu_z: &'static str,
    #[prop(default = "w-48 backdrop-blur-sm")] menu_class: &'static str,
    children: Children,
) -> impl IntoView {
    let size = crate::util::window_size();
    let (left, top) = clamp_context_menu_pos(x, y, size.x, size.y, est_width, est_height);

    view! {
        <>
            <div
                class=format!("fixed inset-0 {backdrop_z}")
                on:click=move |_| on_close.call(())
                on:contextmenu=move |ev| {
                    ev.prevent_default();
                    on_close.call(());
                }
            ></div>
            <div
                class=format!(
                    "fixed {menu_z} {menu_class} rounded-lg bg-panel/95 border border-border shadow-xl py-1"
                )
                style=format!("left:{left}px; top:{top}px")
                role="menu"
            >
                {children()}
            </div>
        </>
    }
}

#[cfg(test)]
mod tests {
    use super::clamp_context_menu_pos;

    #[test]
    fn clamps_to_viewport_edges() {
        assert_eq!(
            clamp_context_menu_pos(120.0, 200.0, 1000.0, 800.0, 196.0, 220.0),
            (120.0, 200.0)
        );
        assert_eq!(
            clamp_context_menu_pos(950.0, 750.0, 1000.0, 800.0, 196.0, 220.0),
            (804.0, 580.0)
        );
        assert_eq!(
            clamp_context_menu_pos(-20.0, 2.0, 1000.0, 800.0, 196.0, 220.0),
            (8.0, 8.0)
        );
        assert_eq!(
            clamp_context_menu_pos(50.0, 50.0, 100.0, 100.0, 196.0, 220.0),
            (8.0, 8.0)
        );
    }
}
