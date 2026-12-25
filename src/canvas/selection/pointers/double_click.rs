use crate::canvas::state::{CanvasInputs, CanvasState};
use crate::model::elements::HitTest;
use crate::model::interaction::{CLICK_MARGIN, HIT_MARGIN};
use crate::model::{Element, Point};
use leptos::{SignalGetUntracked, SignalSet, SignalWith};

fn point_hits_embedded_label(element: &Element, world: Point) -> bool {
    let Some(layout) = crate::model::elements::embedded_text::layout_for_element(element) else {
        return false;
    };
    let local = Point::unrotate(world, layout.center.x, layout.center.y, layout.rotation);
    (local.x - layout.center.x).abs() <= layout.width / 2.0 + CLICK_MARGIN
        && (local.y - layout.center.y).abs() <= layout.height / 2.0 + CLICK_MARGIN
}

/// Try opening the text or chart editor on `element`. When `already_selected` is true,
/// any double-click on a shape supporting embedded text creates/opens its label;
/// otherwise, an existing embedded label must be clicked directly.
fn try_open_element_editor(
    element: &Element,
    world: Point,
    already_selected: bool,
    st: &mut CanvasState,
) -> bool {
    let id = element.id();
    match element {
        Element::Text(text_elem) => {
            st.text_edit
                .begin(id, false, false, text_elem.wrapped.raw.to_string());
            if !already_selected {
                st.selected_ids.set(vec![id]);
            }
            true
        }
        Element::Chart(_) => {
            if let Some(label) = element.data().embedded_text.as_ref() {
                if point_hits_embedded_label(element, world) {
                    st.text_edit
                        .begin(id, true, false, label.wrapped.raw.to_string());
                    if !already_selected {
                        st.selected_ids.set(vec![id]);
                    }
                    return true;
                }
            }
            st.selected_ids.set(vec![id]);
            st.chart_editing_id.set(Some(id));
            true
        }
        element if element.supports_embedded_text() => {
            let direct_path_label = matches!(element, Element::Connector(_) | Element::Line(_));
            if already_selected || direct_path_label {
                let text = element
                    .data()
                    .embedded_text
                    .as_ref()
                    .map(|l| l.wrapped.raw.to_string())
                    .unwrap_or_default();
                let is_new = element.data().embedded_text.is_none();
                st.text_edit.begin(id, true, is_new, text);
                if !already_selected {
                    st.selected_ids.set(vec![id]);
                }
                true
            } else {
                let Some(label) = element.data().embedded_text.as_ref() else {
                    return false;
                };
                if !point_hits_embedded_label(element, world) {
                    return false;
                }
                st.text_edit
                    .begin(id, true, false, label.wrapped.raw.to_string());
                st.selected_ids.set(vec![id]);
                true
            }
        }
        _ => false,
    }
}

/// Enter text-edit mode on double-click of a Text element or embedded text on a shape.
#[inline]
pub(crate) fn handle_text_double_click(
    detail: u32,
    world: Point,
    st: &mut CanvasState,
    props: &CanvasInputs,
) -> bool {
    if detail < 2 {
        return false;
    }

    // If an element is already selected (e.g. from the first click), check if double-click hits it.
    let selected_ids = st.selected_ids.get_untracked();
    if let [single_id] = selected_ids[..] {
        if let Some(element) = props.scene.with(|s| s.element_by_id(single_id)) {
            if element.hit_test(world, CLICK_MARGIN)
                && try_open_element_editor(&element, world, true, st)
            {
                return true;
            }
        }
    }

    let Some(element) = props.scene.with(|scene| {
        let id = scene.hit_test_topmost_unlocked(world, CLICK_MARGIN)?;
        scene.element_by_id(id)
    }) else {
        return false;
    };
    try_open_element_editor(&element, world, false, st)
}

/// Enter group-edit mode on double-click, selecting only the clicked member.
#[inline]
pub(super) fn handle_group_member_double_click(
    detail: u32,
    world: Point,
    st: &mut CanvasState,
    props: &CanvasInputs,
) -> bool {
    if detail < 2 {
        return false;
    }
    let Some(id) = props
        .scene
        .with(|scene| scene.hit_test_topmost_unlocked(world, HIT_MARGIN))
    else {
        return false;
    };
    if let Some(group_id) = props
        .scene
        .with(|s| s.group_containing(id).map(|group| group.id))
    {
        st.group_editing.set(Some(group_id));
        st.selected_ids.set(vec![id]);
        return true;
    }
    false
}
