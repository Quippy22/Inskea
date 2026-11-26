//! SVG icon components used throughout the UI.
//!
/// The source files live in `src/ui/icons/` and come from Lucide 1.59.0
/// (ISC, see `src/ui/icons/LICENSE`). They are inlined at compile time and
/// rendered as outline-only SVGs that inherit the parent text colour.
use leptos::*;

const DEFAULT_CLASS: &str = "w-5 h-5";

/// Extract the markup inside the downloaded `<svg>` wrapper. The files carry
/// a leading license comment, so the opening tag must be located first.
fn inner(markup: &'static str) -> &'static str {
    let Some(svg) = markup.find("<svg") else {
        return "";
    };
    let Some(tag_end) = markup[svg..].find('>') else {
        return "";
    };
    let start = svg + tag_end + 1;
    let end = markup.rfind("</svg>").unwrap_or(markup.len());
    markup.get(start..end).unwrap_or("")
}

fn svg(markup: &'static str, class_name: &'static str) -> impl IntoView {
    view! {
        <svg
            xmlns="http://www.w3.org/2000/svg"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            class=class_name
            aria-hidden="true"
            focusable="false"
            inner_html=inner(markup)
        ></svg>
    }
}

macro_rules! lucide_icons {
    ($($name:ident => $file:literal),* $(,)?) => {
        $(
            pub fn $name() -> impl IntoView {
                svg(include_str!(concat!("icons/", $file)), DEFAULT_CLASS)
            }
        )*
    };
}

lucide_icons! {
    // Tools and canvas modes.
    pencil => "pencil.svg",
    cursor => "mouse-pointer-2.svg",
    hand => "hand.svg",
    eraser => "eraser.svg",
    rect => "square.svg",
    ellipse => "ellipse.svg",
    line => "slash.svg",
    arrow => "arrow-up-right.svg",
    text => "type.svg",
    freehand => "line-squiggle.svg",
    chart => "chart-column.svg",
    frame => "frame.svg",

    // Toolbar and menu.
    home => "house.svg",
    undo => "undo-2.svg",
    redo => "redo-2.svg",
    gear => "settings.svg",
    menu => "menu.svg",
    close => "x.svg",
    check => "check.svg",
    chevron_left => "chevron-left.svg",
    chevron_right => "chevron-right.svg",

    // Edit, clipboard, and layers.
    copy => "copy.svg",
    duplicate => "copy-plus.svg",
    paste => "clipboard.svg",
    send_to_back => "send-to-back.svg",
    send_backward => "arrow-down.svg",
    bring_forward => "arrow-up.svg",
    bring_to_front => "bring-to-front.svg",

    // Element alignment.
    align_left => "align-horizontal-justify-start.svg",
    align_center_h => "align-horizontal-justify-center.svg",
    align_right => "align-horizontal-justify-end.svg",
    align_top => "align-vertical-justify-start.svg",
    align_center_v => "align-vertical-justify-center.svg",
    align_bottom => "align-vertical-justify-end.svg",
    distribute_horizontal => "align-horizontal-distribute-center.svg",
    distribute_vertical => "align-vertical-distribute-center.svg",

    // Text alignment.
    text_align_left => "align-left.svg",
    text_align_center => "align-center.svg",
    text_align_right => "align-right.svg",

    // Grouping, line curvature, and edge styles.
    group => "group.svg",
    ungroup => "ungroup.svg",
    line_straight => "slash.svg",
    line_curved => "spline.svg",
    edge_sharp => "square.svg",
    edge_rounded => "squircle.svg",

    // Connector routing.
    connector_direct => "minus.svg",
    connector_curved => "spline.svg",
    connector_straight => "corner-down-right.svg",

    // Catalogue, Frames, and Docs.
    catalogue => "library-big.svg",
    save_snippet => "bookmark-plus.svg",
    frames_grid => "layout-grid.svg",
    focus => "focus.svg",
    book_open => "book-open.svg",
}

/// Small star shown beside a starred catalogue item.
pub fn star_small() -> impl IntoView {
    svg(include_str!("icons/star.svg"), "w-3.5 h-3.5 fill-current")
}

/// Trash icon sized for a context menu row.
pub fn trash_small() -> impl IntoView {
    svg(include_str!("icons/trash.svg"), "w-4 h-4")
}

/// Folder icon for revealing the global catalogue directory.
pub fn folder_small() -> impl IntoView {
    svg(include_str!("icons/folder-open.svg"), "w-4 h-4")
}

/// Small chevrons for the number-slider stepper.
pub fn chevron_up() -> impl IntoView {
    svg(include_str!("icons/chevron-up.svg"), "w-3 h-3")
}

pub fn chevron_down() -> impl IntoView {
    svg(include_str!("icons/chevron-down.svg"), "w-3 h-3")
}

/// Medium down chevron for foldable tiles and accordions.
pub fn chevron_down_md() -> impl IntoView {
    svg(include_str!("icons/chevron-down.svg"), "w-4 h-4")
}

/// Small focus icon for frame rows and buttons.
pub fn focus_small() -> impl IntoView {
    svg(include_str!("icons/focus.svg"), "w-3.5 h-3.5")
}

/// Small pencil icon for renaming a frame.
pub fn pencil_small() -> impl IntoView {
    svg(include_str!("icons/pencil.svg"), "w-3.5 h-3.5")
}

/// Small book-open icon for entering Frame Read/View mode.
pub fn book_open_small() -> impl IntoView {
    svg(include_str!("icons/book-open.svg"), "w-4 h-4")
}

/// Palette mark used by the theme picker.
pub fn palette() -> impl IntoView {
    svg(include_str!("icons/palette.svg"), "w-4 h-4")
}

#[cfg(test)]
mod tests {
    use super::inner;

    #[test]
    fn extracts_paths_without_the_svg_wrapper() {
        let inner = inner(include_str!("icons/pencil.svg"));
        assert!(inner.contains("<path"));
        assert!(!inner.contains("<svg"));
        assert!(!inner.contains("</svg>"));
    }
}
