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

/// Small pin icon for pinned canvas cards.
pub fn pin_small(filled: bool) -> impl IntoView {
    const PIN_SVG: &str = r#"<svg viewBox="0 0 24 24"><path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>"#;
    if filled {
        svg(PIN_SVG, "w-3.5 h-3.5 fill-current")
    } else {
        svg(PIN_SVG, "w-3.5 h-3.5")
    }
}

/// Small search magnifying glass icon.
pub fn search_small() -> impl IntoView {
    const SEARCH_SVG: &str = r#"<svg viewBox="0 0 24 24"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg>"#;
    svg(SEARCH_SVG, "w-3.5 h-3.5")
}

/// Small plus icon.
pub fn plus_small() -> impl IntoView {
    const PLUS_SVG: &str =
        r#"<svg viewBox="0 0 24 24"><path d="M5 12h14"/><path d="M12 5v14"/></svg>"#;
    svg(PLUS_SVG, "w-3.5 h-3.5")
}

/// Small image icon for custom card covers.
pub fn image_small() -> impl IntoView {
    const IMG_SVG: &str = r#"<svg viewBox="0 0 24 24"><rect width="18" height="18" x="3" y="3" rx="2" ry="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/></svg>"#;
    svg(IMG_SVG, "w-3.5 h-3.5")
}

/// Small horizontal ellipsis icon for card action menus.
pub fn more_small() -> impl IntoView {
    const MORE_SVG: &str = r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="1" fill="currentColor"/><circle cx="19" cy="12" r="1" fill="currentColor"/><circle cx="5" cy="12" r="1" fill="currentColor"/></svg>"#;
    svg(MORE_SVG, "w-3.5 h-3.5")
}

/// Back arrow icon used to return to the Main Menu from the canvas.
pub fn arrow_left() -> impl IntoView {
    const ARROW_LEFT_SVG: &str =
        r#"<svg viewBox="0 0 24 24"><path d="m12 19-7-7 7-7"/><path d="M19 12H5"/></svg>"#;
    svg(ARROW_LEFT_SVG, DEFAULT_CLASS)
}

/// Small close (`×`) icon for dismissible controls such as toast notices.
pub fn close_small() -> impl IntoView {
    svg(include_str!("icons/x.svg"), "w-3.5 h-3.5")
}

/// Small info circle icon for informational notifications.
pub fn info_small() -> impl IntoView {
    const INFO_SVG: &str = r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/></svg>"#;
    svg(INFO_SVG, "w-3.5 h-3.5")
}

/// Small check-circle icon for success notifications.
pub fn check_circle_small() -> impl IntoView {
    const CHECK_CIRCLE_SVG: &str = r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/></svg>"#;
    svg(CHECK_CIRCLE_SVG, "w-3.5 h-3.5")
}

/// Small alert-circle icon for error notifications.
pub fn alert_circle_small() -> impl IntoView {
    const ALERT_CIRCLE_SVG: &str = r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/></svg>"#;
    svg(ALERT_CIRCLE_SVG, "w-3.5 h-3.5")
}

/// Small download icon for update-available notifications.
pub fn download_small() -> impl IntoView {
    const DOWNLOAD_SVG: &str = r#"<svg viewBox="0 0 24 24"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/></svg>"#;
    svg(DOWNLOAD_SVG, "w-3.5 h-3.5")
}

/// Pipette / eyedropper icon for sampling element styles.
pub fn pipette() -> impl IntoView {
    const PIPETTE_SVG: &str = r#"<svg viewBox="0 0 24 24"><path d="m2 22 1-1h3l9-9"/><path d="M3 21v-3l9-9"/><path d="m15 6 3.4-3.4a2.1 2.1 0 1 1 3 3L18 9l.4.4a2.1 2.1 0 1 1-3 3l-3.8-3.8a2.1 2.1 0 1 1 3-3l.4.4Z"/></svg>"#;
    svg(PIPETTE_SVG, "w-4 h-4")
}

/// Paintbrush icon for pasting copied styles.
pub fn paintbrush() -> impl IntoView {
    const BRUSH_SVG: &str = r#"<svg viewBox="0 0 24 24"><path d="m14.622 17.897-10.68-2.913"/><path d="M18.376 2.622a1 1 0 1 1 3.002 3.002L17.36 9.643a.5.5 0 0 0 0 .707l.944.944a2.41 2.41 0 0 1 0 3.408l-.944.944a.5.5 0 0 1-.707 0L8.354 7.348a.5.5 0 0 1 0-.707l.944-.944a2.41 2.41 0 0 1 3.408 0l.944.944a.5.5 0 0 0 .707 0z"/><path d="M9 8c-1.804 2.71-3.97 3.46-6.583 3.948a.507.507 0 0 0-.302.819l7.32 8.883a1 1 0 0 0 1.185.204C12.735 20.405 16 16.792 16 15"/></svg>"#;
    svg(BRUSH_SVG, "w-4 h-4")
}

/// Padlock icon for locked elements.
pub fn lock_small() -> impl IntoView {
    const LOCK_SVG: &str = r#"<svg viewBox="0 0 24 24"><rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>"#;
    svg(LOCK_SVG, "w-4 h-4")
}

/// Open padlock icon for unlocking elements.
pub fn unlock_small() -> impl IntoView {
    const UNLOCK_SVG: &str = r#"<svg viewBox="0 0 24 24"><rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 9.9-1"/></svg>"#;
    svg(UNLOCK_SVG, "w-4 h-4")
}

/// Flip horizontal icon.
pub fn flip_horizontal() -> impl IntoView {
    const FLIP_H_SVG: &str = r#"<svg viewBox="0 0 24 24"><path d="M12 3v18"/><path d="m8 7-5 5 5 5V7Z"/><path d="m16 7 5 5-5 5V7Z"/></svg>"#;
    svg(FLIP_H_SVG, "w-4 h-4")
}

/// Flip vertical icon.
pub fn flip_vertical() -> impl IntoView {
    const FLIP_V_SVG: &str = r#"<svg viewBox="0 0 24 24"><path d="M3 12h18"/><path d="m7 8 5-5 5 5H7Z"/><path d="m7 16 5 5 5-5H7Z"/></svg>"#;
    svg(FLIP_V_SVG, "w-4 h-4")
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
