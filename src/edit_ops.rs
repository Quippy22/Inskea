use crate::model::elements::{Bounds, Offset};
use crate::model::{
    Alignment, Color, ConnectionEnd, ConnectorVariant, Distribution, Element, ElementId,
    ElementStyle, Group, LayerOrder, LineStyle, Point, Rect, Scene, TextAlign,
};
use leptos::{
    RwSignal, SignalGet, SignalGetUntracked, SignalSet, SignalUpdate, SignalWithUntracked,
};
use std::collections::HashMap;
use std::rc::Rc;

/// Copied visual style properties for style eyedropper & copy/paste style.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedStyle {
    pub style: ElementStyle,
    pub line_style: Option<LineStyle>,
    pub connector_variant: Option<ConnectorVariant>,
    pub text_align: Option<TextAlign>,
    pub embedded_text_color: Option<Color>,
}

impl CopiedStyle {
    pub fn from_element(element: &Element) -> Self {
        let style = element.data().style.clone();
        let line_style = match element {
            Element::Line(line) => Some(line.line_style.clone()),
            Element::Connector(conn) => Some(conn.line_style.clone()),
            _ => None,
        };
        let connector_variant = match element {
            Element::Connector(conn) => Some(conn.variant),
            _ => None,
        };
        let text_align = match element {
            Element::Text(text) => Some(text.align),
            _ => None,
        };
        let embedded_text_color = element.data().embedded_text.as_ref().map(|l| l.color);
        Self {
            style,
            line_style,
            connector_variant,
            text_align,
            embedded_text_color,
        }
    }

    pub fn apply_to(&self, element: &mut Element) {
        element.data_mut().style = self.style.clone();
        if let Some(color) = self.embedded_text_color {
            if let Some(label) = element.data_mut().embedded_text.as_mut() {
                label.color = color;
            }
        }
        match element {
            Element::Line(line) => {
                if let Some(ref ls) = self.line_style {
                    line.line_style = ls.clone();
                }
            }
            Element::Connector(conn) => {
                if let Some(ref ls) = self.line_style {
                    conn.line_style = ls.clone();
                }
                if let Some(variant) = self.connector_variant {
                    conn.variant = variant;
                }
            }
            Element::Text(text) => {
                if let Some(align) = self.text_align {
                    text.align = align;
                }
            }
            _ => {}
        }
    }
}

/// Copy style from the first selected element (or hovered element if nothing is selected).
pub fn copy_style(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    cursor_world: Point,
    style_clipboard: RwSignal<Option<CopiedStyle>>,
    defaults: Option<crate::canvas::DefaultStyles>,
) -> bool {
    let target_id = selected_ids.with_untracked(|ids| {
        ids.first().copied().or_else(|| {
            scene.with_untracked(|s| {
                s.hit_test_topmost(cursor_world, crate::model::interaction::CLICK_MARGIN)
            })
        })
    });
    let Some(id) = target_id else {
        return false;
    };
    let sampled =
        scene.with_untracked(|s| s.with_element(id, |el, _| CopiedStyle::from_element(el)));
    let Some(copied) = sampled else {
        return false;
    };
    if let Some(defaults) = defaults {
        defaults.element.set(copied.style.clone());
        if let Some(ref ls) = copied.line_style {
            defaults.line.set(ls.clone());
        }
        if let Some(v) = copied.connector_variant {
            defaults.connector_variant.set(v);
        }
    }
    style_clipboard.set(Some(copied));
    true
}

/// Paste the stored style onto all selected elements.
pub fn paste_style(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    style_clipboard: RwSignal<Option<CopiedStyle>>,
    push_snapshot: &Rc<dyn Fn()>,
) -> bool {
    let Some(copied) = style_clipboard.get_untracked() else {
        return false;
    };
    let ids = selected_ids.get_untracked();
    if ids.is_empty() {
        return false;
    }
    mutate_scene(scene, push_snapshot, |s| {
        let mut applied = false;
        for &id in &ids {
            if let Some(mut el) = s.element_by_id_mut(id) {
                copied.apply_to(&mut el);
                applied = true;
            }
        }
        applied
    })
}

/// Eyedropper at `cursor_world`: samples the hovered element's style into the
/// style clipboard & draw defaults, and if a different selection is active,
/// applies the sampled style directly to the selection.
pub fn eyedrop_style_at(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    cursor_world: Point,
    style_clipboard: RwSignal<Option<CopiedStyle>>,
    defaults: crate::canvas::DefaultStyles,
    push_snapshot: &Rc<dyn Fn()>,
) -> Option<&'static str> {
    let hit_id = scene.with_untracked(|s| {
        s.hit_test_topmost(cursor_world, crate::model::interaction::CLICK_MARGIN)
    })?;
    let copied =
        scene.with_untracked(|s| s.with_element(hit_id, |el, _| CopiedStyle::from_element(el)))?;
    defaults.element.set(copied.style.clone());
    if let Some(ref ls) = copied.line_style {
        defaults.line.set(ls.clone());
    }
    if let Some(v) = copied.connector_variant {
        defaults.connector_variant.set(v);
    }
    style_clipboard.set(Some(copied.clone()));

    let sel = selected_ids.get_untracked();
    if !sel.is_empty() && !(sel.len() == 1 && sel[0] == hit_id) {
        mutate_scene(scene, push_snapshot, |s| {
            for &id in &sel {
                if let Some(mut el) = s.element_by_id_mut(id) {
                    copied.apply_to(&mut el);
                }
            }
        });
        return Some("Applied sampled style");
    }
    Some("Sampled style")
}

/// Toggle lock state on the selected elements (or unlock a hovered locked element
/// when nothing is selected). Locking clears the newly locked elements from
/// selection so they immediately stay out of the way.
pub fn toggle_lock_selection(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    cursor_world: Point,
    push_snapshot: &Rc<dyn Fn()>,
) -> Option<&'static str> {
    let ids = selected_ids.get_untracked();
    if ids.is_empty() {
        let hovered_locked = scene.with_untracked(|s| {
            let id = s.hit_test_topmost(cursor_world, crate::model::interaction::CLICK_MARGIN)?;
            let is_locked = s
                .with_element(id, |el, _| el.data().locked)
                .unwrap_or(false);
            is_locked.then_some(id)
        });
        let id = hovered_locked?;
        mutate_scene(scene, push_snapshot, |s| {
            if let Some(mut el) = s.element_by_id_mut(id) {
                el.data_mut().locked = false;
            }
        });
        selected_ids.set(vec![id]);
        return Some("Unlocked element");
    }

    let any_unlocked = scene.with_untracked(|s| {
        ids.iter().any(|&id| {
            s.with_element(id, |el, _| !el.data().locked)
                .unwrap_or(false)
        })
    });
    let target_locked = any_unlocked;
    mutate_scene(scene, push_snapshot, |s| {
        for &id in &ids {
            if let Some(mut el) = s.element_by_id_mut(id) {
                el.data_mut().locked = target_locked;
            }
        }
    });
    if target_locked {
        selected_ids.set(Vec::new());
        Some("Locked elements")
    } else {
        Some("Unlocked elements")
    }
}

/// Unlock every locked element in the scene. Returns the count unlocked.
pub fn unlock_all(scene: RwSignal<Scene>, push_snapshot: &Rc<dyn Fn()>) -> usize {
    let locked_ids: Vec<ElementId> = scene.with_untracked(|s| {
        let mut out = Vec::new();
        s.for_each_element(|el| {
            if el.data().locked {
                out.push(el.id());
            }
        });
        out
    });
    if locked_ids.is_empty() {
        return 0;
    }
    let count = locked_ids.len();
    mutate_scene(scene, push_snapshot, |s| {
        for id in locked_ids {
            if let Some(mut el) = s.element_by_id_mut(id) {
                el.data_mut().locked = false;
            }
        }
    });
    count
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlipAxis {
    Horizontal,
    Vertical,
}

fn mirror_point(point: &mut Point, center: Point, axis: FlipAxis) {
    match axis {
        FlipAxis::Horizontal => point.x = 2.0 * center.x - point.x,
        FlipAxis::Vertical => point.y = 2.0 * center.y - point.y,
    }
}

fn mirror_connection_index(point: u8, axis: FlipAxis) -> u8 {
    if point >= 9 {
        return point;
    }
    let row = point / 3;
    let col = point % 3;
    match axis {
        FlipAxis::Horizontal => row * 3 + (2 - col),
        FlipAxis::Vertical => (2 - row) * 3 + col,
    }
}

fn flip_element(
    element: &mut Element,
    center: Point,
    axis: FlipAxis,
    selected_set: &std::collections::HashSet<ElementId>,
) {
    match element {
        Element::Line(line) => {
            for p in line.points.iter_mut() {
                mirror_point(p, center, axis);
            }
            mirror_point(&mut line.data.world_point, center, axis);
        }
        Element::Freehand(fh) => {
            for p in fh.points.iter_mut() {
                mirror_point(p, center, axis);
            }
            mirror_point(&mut fh.data.world_point, center, axis);
        }
        Element::Connector(conn) => {
            for p in conn.points.iter_mut() {
                mirror_point(p, center, axis);
            }
            mirror_point(&mut conn.data.world_point, center, axis);
            if let Some(bend) = conn.curve_bend.as_mut() {
                *bend = -*bend;
            }
            conn.elbow_angle = -conn.elbow_angle;
            for binding in [&mut conn.start_binding, &mut conn.end_binding] {
                if let Some(end) = binding {
                    if selected_set.contains(&end.element) {
                        end.point = mirror_connection_index(end.point, axis);
                    } else {
                        *binding = None;
                    }
                }
            }
        }
        _ => {
            let data = element.data_mut();
            match axis {
                FlipAxis::Horizontal => {
                    data.world_point.x = 2.0 * center.x - (data.world_point.x + data.width);
                }
                FlipAxis::Vertical => {
                    data.world_point.y = 2.0 * center.y - (data.world_point.y + data.height);
                }
            }
            if data.rotation != 0.0 {
                data.rotation = -data.rotation;
            }
        }
    }
}

/// Mirror the unlocked selected elements horizontally or vertically around
/// their combined bounding-box center.
pub fn flip_selection(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    axis: FlipAxis,
    push_snapshot: &Rc<dyn Fn()>,
) -> bool {
    let ids: Vec<ElementId> = selected_ids.with_untracked(|sel| {
        scene.with_untracked(|s| {
            sel.iter()
                .copied()
                .filter(|&id| {
                    s.with_element(id, |el, _| !el.data().locked)
                        .unwrap_or(false)
                })
                .collect()
        })
    });
    if ids.is_empty() {
        return false;
    }

    let Some(bounds) = scene.with_untracked(|s| {
        let els = s.elements_for_ids(&ids);
        els.iter()
            .map(Bounds::bounds)
            .reduce(|acc, r| acc.union(&r))
    }) else {
        return false;
    };
    let center = bounds.center();
    let selected_set: std::collections::HashSet<ElementId> = ids.iter().copied().collect();

    mutate_scene(scene, push_snapshot, |s| {
        for &id in &ids {
            if let Some(mut el) = s.element_by_id_mut(id) {
                flip_element(&mut el, center, axis, &selected_set);
            }
        }
        for &id in &ids {
            s.refresh_connectors_for(id);
        }
        true
    })
}

/// Copied elements plus the group structure they carried.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Clipboard {
    pub elements: Vec<Element>,
    /// Groups referencing the original element ids of `elements`.
    pub groups: Vec<Group>,
}

/// Serialized payload for copying/pasting Inskea elements across windows/sessions.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ClipboardPayload {
    pub inskea_clipboard: bool,
    pub elements: Vec<Element>,
    pub groups: Vec<Group>,
}

#[cfg(target_arch = "wasm32")]
#[derive(serde::Serialize)]
struct ClipboardPayloadRef<'a> {
    inskea_clipboard: bool,
    elements: &'a [Element],
    groups: &'a [Group],
}

/// Apply one scene mutation at the standard undo boundary.
pub fn mutate_scene<R>(
    scene: RwSignal<Scene>,
    push_snapshot: &Rc<dyn Fn()>,
    mutation: impl FnOnce(&mut Scene) -> R,
) -> R {
    (push_snapshot)();
    let mut result = None;
    scene.update(|s| {
        result = Some(mutation(s));
    });
    result.expect("mutation ran")
}

/// Store copies of the currently selected elements in the clipboard,
/// keeping the group structure so paste can regroup the copies.
/// Returns `true` if at least one element was copied.
pub fn copy_selection(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    clipboard: RwSignal<Clipboard>,
) -> bool {
    let ids = selected_ids.get_untracked();
    if ids.is_empty() {
        return false;
    }
    let (els, groups) =
        scene.with_untracked(|s| (s.elements_for_ids(&ids), s.groups_for_ids(&ids)));
    if els.is_empty() {
        return false;
    }

    #[cfg(target_arch = "wasm32")]
    {
        if let Some(w) = web_sys::window() {
            let clipboard_text = match els.as_slice() {
                [Element::Text(t)] => Some(t.wrapped.raw.to_string()),
                _ => serde_json::to_string(&ClipboardPayloadRef {
                    inskea_clipboard: true,
                    elements: &els,
                    groups: &groups,
                })
                .ok(),
            };
            if let Some(text) = clipboard_text {
                let _ = w.navigator().clipboard().write_text(&text);
            }
        }
    }

    clipboard.set(Clipboard {
        elements: els,
        groups,
    });
    true
}

/// Remap a copied/seeded group's original member ids to their new clones.
fn regroup_clones(scene: &mut Scene, groups: &[Group], id_map: &HashMap<ElementId, ElementId>) {
    for g in groups {
        let members = g
            .members
            .iter()
            .filter_map(|m| id_map.get(m).copied())
            .collect::<Vec<_>>();
        if members.len() >= 2 {
            scene.create_group(&members);
        }
    }
}

type ConnectorBindings = (Option<ConnectionEnd>, Option<ConnectionEnd>);

/// Take a copied connector's bindings before it is offset. Bound endpoints do
/// not move with `offset`, so detaching first lets the whole copy shift and
/// keeps the original targets available for remapping.
fn take_connector_bindings(element: &mut Element) -> ConnectorBindings {
    let Element::Connector(connector) = element else {
        return (None, None);
    };
    let bindings = (connector.start_binding, connector.end_binding);
    connector.start_binding = None;
    connector.end_binding = None;
    bindings
}

/// Point copied connector bindings at the cloned shapes. A binding whose
/// shape was not copied stays detached, so the clone moves on its own.
fn restore_connector_bindings(
    element: &mut Element,
    bindings: ConnectorBindings,
    id_map: &HashMap<ElementId, ElementId>,
) {
    let Element::Connector(connector) = element else {
        return;
    };
    let remap = |binding: ConnectionEnd| {
        id_map.get(&binding.element).map(|&new| ConnectionEnd {
            element: new,
            point: binding.point,
        })
    };
    connector.start_binding = bindings.0.and_then(remap);
    connector.end_binding = bindings.1.and_then(remap);
}

/// Insert copies of `elements`, offset by `(dx, dy)`, giving each a fresh id.
/// Groups among the copies are rebuilt and connector bindings are remapped, so
/// a pasted or duplicated shape stays attached to the copies of its targets.
/// Returns the new element ids in insertion order.
pub(crate) fn insert_elements(
    scene: &mut Scene,
    elements: Vec<Element>,
    groups: &[Group],
    dx: f64,
    dy: f64,
) -> Vec<ElementId> {
    let mut new_ids = Vec::with_capacity(elements.len());
    let mut id_map = HashMap::with_capacity(elements.len());
    let mut pending_bindings = Vec::new();
    for mut element in elements {
        let old_id = element.id();
        let bindings = take_connector_bindings(&mut element);
        element.offset(dx, dy);
        element.data_mut().id = 0;
        if let Element::Frame(frame) = &mut element {
            frame.frame_order = 0;
            if frame
                .name
                .strip_prefix("Frame ")
                .is_some_and(|rest| rest.trim().parse::<u32>().is_ok())
            {
                frame.name.clear();
            }
        }
        let new_id = scene.add_element(element);
        new_ids.push(new_id);
        id_map.insert(old_id, new_id);
        if bindings.0.is_some() || bindings.1.is_some() {
            pending_bindings.push((new_id, bindings));
        }
    }
    for (new_id, bindings) in pending_bindings {
        if let Some(mut element) = scene.element_by_id_mut(new_id) {
            restore_connector_bindings(&mut element, bindings, &id_map);
        }
    }
    regroup_clones(scene, groups, &id_map);
    new_ids
}

/// Clone every selected element, offset by 20px, and select the clones.
/// Duplicates keep the group structure of the original selection.
pub fn duplicate_selection(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    push_snapshot: &Rc<dyn Fn()>,
) -> bool {
    let ids = selected_ids.get();
    if ids.is_empty() {
        return false;
    }
    let mut new_ids = Vec::new();
    mutate_scene(scene, push_snapshot, |s| {
        let elements = s.elements_for_ids(&ids);
        let groups = s.groups_for_ids(&ids);
        new_ids = insert_elements(s, elements, &groups, 20.0, 20.0);
    });
    selected_ids.set(new_ids);
    true
}

/// Group the selected elements into one persistent group. Returns true if a group was created.
pub fn group_selection(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    push_snapshot: &Rc<dyn Fn()>,
) -> bool {
    let ids = selected_ids.get();
    if scene.with_untracked(|s| crate::model::selection_item_count(s, &ids)) < 2 {
        return false;
    }
    mutate_scene(scene, push_snapshot, |s| s.create_group(&ids));
    true
}

/// Dissolve every group touching the selection; the members stay in the scene.
/// Returns true if any groups were removed.
pub fn ungroup_selection(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    push_snapshot: &Rc<dyn Fn()>,
) -> bool {
    let ids = selected_ids.get();
    if ids.is_empty() {
        return false;
    }
    let mut removed = false;
    mutate_scene(scene, push_snapshot, |s| {
        removed = !s.remove_groups_containing(&ids).is_empty();
    });
    removed
}

/// Union bounds of `elements`, or `None` when the slice is empty.
pub(crate) fn elements_bounds(elements: &[Element]) -> Option<Rect> {
    elements
        .iter()
        .map(Bounds::bounds)
        .reduce(|left, right| left.union(&right))
}

/// Insert elements centred on `target`, restoring groups among them, and select
/// the inserted elements. Returns the new element ids in insertion order.
pub fn paste_elements(
    scene: RwSignal<Scene>,
    elements: Vec<Element>,
    groups: &[Group],
    selected_ids: RwSignal<Vec<ElementId>>,
    push_snapshot: &Rc<dyn Fn()>,
    target: Point,
) -> Vec<ElementId> {
    let Some(bounds) = elements_bounds(&elements) else {
        return Vec::new();
    };
    let center = bounds.center();
    let dx = target.x - center.x;
    let dy = target.y - center.y;
    let mut new_ids = Vec::new();
    mutate_scene(scene, push_snapshot, |s| {
        new_ids = insert_elements(s, elements, groups, dx, dy);
    });
    selected_ids.set(new_ids.clone());
    new_ids
}

/// Insert all clipboard elements centred on the cursor and select the new
/// elements. Pasting a copied group restores its grouping.
pub fn paste_clipboard(
    scene: RwSignal<Scene>,
    clipboard: RwSignal<Clipboard>,
    selected_ids: RwSignal<Vec<ElementId>>,
    push_snapshot: &Rc<dyn Fn()>,
    cursor_world: RwSignal<Point>,
) {
    let Clipboard {
        elements: els,
        groups,
    } = clipboard.get();
    if els.is_empty() {
        return;
    }
    let target = cursor_world.get();
    paste_elements(scene, els, &groups, selected_ids, push_snapshot, target);
}

/// Create a new text element from raw text, sized and centered at `target`.
pub fn paste_text_to_scene(
    scene: &mut Scene,
    text: &str,
    target: Point,
    default_style: crate::model::ElementStyle,
) -> Option<ElementId> {
    let text = text.replace("\r\n", "\n");
    if text.trim().is_empty() {
        return None;
    }
    let fs = default_style
        .font_size
        .max(crate::model::elements::text::MIN_FONT_SIZE);
    let natural_w = crate::model::elements::text::natural_line_width(
        &text,
        fs,
        crate::model::elements::text::FONT_FAMILY,
    );
    let width = if natural_w > 800.0 { 800.0 } else { natural_w };

    let mut data = crate::model::ElementData::new(0);
    data.world_point = target;
    data.width = width;
    data.style = default_style;

    let mut text_elem = crate::model::Text {
        data,
        wrapped: crate::model::elements::text::WrappedText::new(&text),
        align: crate::model::TextAlign::Left,
    };
    text_elem.recalc();

    // Center around target point
    text_elem.data.world_point = Point::new(
        target.x - text_elem.data.width / 2.0,
        target.y - text_elem.data.height / 2.0,
    );

    Some(scene.add_element(text_elem.into()))
}

/// Reorder the selection as one z-order block, including complete groups.
pub fn reorder_selection(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    direction: LayerOrder,
    push_snapshot: &Rc<dyn Fn()>,
) {
    let ids = selected_ids.get();
    if ids.is_empty() {
        return;
    }
    mutate_scene(scene, push_snapshot, |s| {
        s.reorder_selection(&ids, direction);
    });
}

/// Align selected elements or complete groups against the outer selection bounds or enclosing frame.
pub fn align_selection(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    alignment: Alignment,
    push_snapshot: &Rc<dyn Fn()>,
) -> bool {
    let ids = selected_ids.get();
    if ids.is_empty() {
        return false;
    }
    let can = scene.with_untracked(|s| crate::model::can_align_selection(s, &ids));
    if !can {
        return false;
    }
    mutate_scene(scene, push_snapshot, |s| {
        crate::model::align_selection(s, &ids, alignment);
    });
    true
}

/// Distribute selected elements or complete groups with equal gaps.
pub fn distribute_selection(
    scene: RwSignal<Scene>,
    selected_ids: RwSignal<Vec<ElementId>>,
    distribution: Distribution,
    push_snapshot: &Rc<dyn Fn()>,
) -> bool {
    let ids = selected_ids.get();
    if scene.with_untracked(|s| crate::model::selection_item_count(s, &ids)) < 3 {
        return false;
    }
    mutate_scene(scene, push_snapshot, |s| {
        crate::model::distribute_selection(s, &ids, distribution);
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::elements::rect::Rectangle;
    use crate::model::{Connector, ConnectorVariant, ElementData, LineStyle};

    fn scene_with_three() -> Scene {
        let mut s = Scene::new();
        for _ in 0..3 {
            s.add_element(Element::Rectangle(Rectangle {
                data: ElementData::new(0),
            }));
        }
        s
    }

    #[test]
    fn regroup_remaps_full_group() {
        let mut s = scene_with_three();
        let groups = vec![Group {
            id: 1,
            members: vec![1, 2],
        }];
        let id_map = HashMap::from([(1, 4), (2, 5)]);
        regroup_clones(&mut s, &groups, &id_map);
        assert_eq!(s.groups.len(), 1);
        assert_eq!(s.groups[0].members, vec![4, 5]);
    }

    #[test]
    fn regroup_skips_unmapped_members() {
        let mut s = scene_with_three();
        let groups = vec![Group {
            id: 1,
            members: vec![2, 3],
        }];
        let id_map = HashMap::from([(2, 4)]);
        regroup_clones(&mut s, &groups, &id_map);
        assert!(s.groups.is_empty());
    }

    #[test]
    fn copied_connector_bindings_follow_cloned_shapes() {
        let mut element: Element = Connector {
            data: ElementData::new(1),
            points: vec![Point::new(0.0, 0.0), Point::new(50.0, 0.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Direct,
            start_binding: Some(ConnectionEnd::new(1, 2)),
            end_binding: Some(ConnectionEnd::new(2, 6)),
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
            label_position: 0.5,
        }
        .into();

        let bindings = take_connector_bindings(&mut element);
        if let Element::Connector(connector) = &element {
            assert_eq!(connector.start_binding, None);
            assert_eq!(connector.end_binding, None);
        }
        // With the bindings detached, the copy offsets as one piece.
        element.offset(20.0, 20.0);
        let Element::Connector(connector) = &element else {
            panic!("expected connector");
        };
        assert_eq!(connector.points[0], Point::new(20.0, 20.0));
        assert_eq!(connector.points[1], Point::new(70.0, 20.0));

        let id_map = HashMap::from([(1, 10)]);
        restore_connector_bindings(&mut element, bindings, &id_map);
        let Element::Connector(connector) = &element else {
            panic!("expected connector");
        };
        assert_eq!(
            connector.start_binding,
            Some(ConnectionEnd {
                element: 10,
                point: 2
            })
        );
        // Shape 2 was not copied, so that end stays free.
        assert_eq!(connector.end_binding, None);
    }

    #[test]
    fn regroup_partial_group_keeps_paste_pair() {
        let mut s = scene_with_three();
        s.create_group(&[1, 2, 3]);
        let groups = s.groups.clone();
        let id_map = HashMap::from([(1, 4), (2, 5)]);
        regroup_clones(&mut s, &groups, &id_map);
        assert_eq!(s.groups.len(), 2);
        let new_group = s.groups.iter().find(|g| !g.members.contains(&1)).unwrap();
        assert_eq!(new_group.members, vec![4, 5]);
    }

    #[test]
    fn paste_text_creates_element_centered() {
        let mut scene = Scene::new();
        let target = Point::new(100.0, 200.0);
        let id = paste_text_to_scene(
            &mut scene,
            "Hello World\nLine 2",
            target,
            crate::model::ElementStyle::default(),
        )
        .expect("text should be pasted");

        let el = scene.element_by_id(id).expect("element exists");
        let Element::Text(text) = el else {
            panic!("expected text element");
        };
        assert_eq!(text.wrapped.raw.as_str(), "Hello World\nLine 2");
        let bounds = text.bounds();
        let center = bounds.center();
        assert!((center.x - target.x).abs() < 1.0);
        assert!((center.y - target.y).abs() < 1.0);
    }

    #[test]
    fn paste_empty_or_whitespace_text_returns_none() {
        let mut scene = Scene::new();
        let target = Point::new(0.0, 0.0);
        assert!(paste_text_to_scene(&mut scene, "", target, Default::default()).is_none());
        assert!(paste_text_to_scene(&mut scene, "   \n\t  ", target, Default::default()).is_none());
    }

    #[test]
    fn clipboard_payload_serialization_roundtrip() {
        let payload = ClipboardPayload {
            inskea_clipboard: true,
            elements: vec![],
            groups: vec![],
        };
        let json = serde_json::to_string(&payload).unwrap();
        let decoded: ClipboardPayload = serde_json::from_str(&json).unwrap();
        assert!(decoded.inskea_clipboard);
        assert!(decoded.elements.is_empty());
    }

    #[test]
    fn copy_selection_returns_false_when_empty_and_preserves_clipboard() {
        let runtime = leptos::create_runtime();
        let scene = leptos::create_rw_signal(scene_with_three());
        let selected_ids = leptos::create_rw_signal(Vec::new());
        let clipboard = leptos::create_rw_signal(Clipboard::default());

        assert!(!copy_selection(scene, selected_ids, clipboard));
        assert!(clipboard.get_untracked().elements.is_empty());

        selected_ids.set(vec![1]);
        assert!(copy_selection(scene, selected_ids, clipboard));
        assert_eq!(clipboard.get_untracked().elements.len(), 1);

        // Copying with empty selection leaves the previous clipboard intact.
        selected_ids.set(Vec::new());
        assert!(!copy_selection(scene, selected_ids, clipboard));
        assert_eq!(clipboard.get_untracked().elements.len(), 1);

        runtime.dispose();
    }

    #[test]
    fn copy_and_paste_style_transfers_visual_properties_without_altering_geometry() {
        use crate::model::{Ellipse, StrokeStyle};

        let runtime = leptos::create_runtime();
        let mut s = Scene::new();
        let mut src_data = ElementData::new(0);
        src_data.world_point = Point::new(0.0, 0.0);
        src_data.width = 100.0;
        src_data.height = 60.0;
        src_data.style.stroke_color = Color::new("#FF00AA");
        src_data.style.fill_color = Some(Color::new("#112233"));
        src_data.style.stroke_width = 5.0;
        src_data.style.stroke_style = StrokeStyle::Dashed;
        src_data.style.opacity = 0.65;
        let id1 = s.add_element(Element::Rectangle(Rectangle { data: src_data }));

        let mut dst_data = ElementData::new(0);
        dst_data.world_point = Point::new(250.0, 80.0);
        dst_data.width = 140.0;
        dst_data.height = 90.0;
        let id2 = s.add_element(Element::Ellipse(Ellipse { data: dst_data }));

        let scene = leptos::create_rw_signal(s);
        let selected_ids = leptos::create_rw_signal(vec![id1]);
        let style_cb = leptos::create_rw_signal(None);
        let snap: Rc<dyn Fn()> = Rc::new(|| {});

        assert!(copy_style(
            scene,
            selected_ids,
            Point::new(0.0, 0.0),
            style_cb,
            None
        ));
        selected_ids.set(vec![id2]);
        assert!(paste_style(scene, selected_ids, style_cb, &snap));

        let updated = scene.with_untracked(|sc| sc.element_by_id(id2).unwrap());
        assert_eq!(updated.data().world_point, Point::new(250.0, 80.0));
        assert_eq!(updated.data().width, 140.0);
        assert_eq!(updated.data().style.stroke_color, Color::new("#FF00AA"));
        assert_eq!(updated.data().style.fill_color, Some(Color::new("#112233")));
        assert_eq!(updated.data().style.stroke_width, 5.0);
        assert_eq!(updated.data().style.stroke_style, StrokeStyle::Dashed);
        assert!((updated.data().style.opacity - 0.65).abs() < 1e-9);

        runtime.dispose();
    }

    #[test]
    fn locking_skips_unlocked_hit_testing_and_marquee_until_unlocked() {
        let runtime = leptos::create_runtime();
        let mut s = Scene::new();
        let mut r1 = ElementData::new(0);
        r1.world_point = Point::new(0.0, 0.0);
        r1.width = 100.0;
        r1.height = 100.0;
        r1.style.fill_color = Some(Color::new("#222222"));
        let id1 = s.add_element(Element::Rectangle(Rectangle { data: r1 }));

        let mut r2 = ElementData::new(0);
        r2.world_point = Point::new(10.0, 10.0);
        r2.width = 80.0;
        r2.height = 80.0;
        r2.style.fill_color = Some(Color::new("#333333"));
        let id2 = s.add_element(Element::Rectangle(Rectangle { data: r2 }));

        let scene = leptos::create_rw_signal(s);
        let selected_ids = leptos::create_rw_signal(vec![id2]);
        let snap: Rc<dyn Fn()> = Rc::new(|| {});

        assert_eq!(
            toggle_lock_selection(scene, selected_ids, Point::new(50.0, 50.0), &snap),
            Some("Locked elements")
        );
        assert!(selected_ids.get_untracked().is_empty());

        // Unlocked hit-test skips locked topmost element id2 and hits id1 underneath.
        assert_eq!(
            scene.with_untracked(|sc| sc.hit_test_topmost_unlocked(Point::new(50.0, 50.0), 4.0)),
            Some(id1)
        );
        // Unfiltered hit-test (for right-click unlock) still finds id2.
        assert_eq!(
            scene.with_untracked(|sc| sc.hit_test_topmost(Point::new(50.0, 50.0), 4.0)),
            Some(id2)
        );
        // Marquee containment skips locked id2.
        assert_eq!(
            scene.with_untracked(
                |sc| sc.elements_contained_in(Rect::new(-10.0, -10.0, 200.0, 200.0))
            ),
            vec![id1]
        );

        assert_eq!(unlock_all(scene, &snap), 1);
        assert_eq!(
            scene.with_untracked(|sc| sc.hit_test_topmost_unlocked(Point::new(50.0, 50.0), 4.0)),
            Some(id2)
        );

        runtime.dispose();
    }

    #[test]
    fn flip_selection_mirrors_boxes_rotations_and_lines() {
        use crate::model::{Line, LineStyle};

        let runtime = leptos::create_runtime();
        let mut s = Scene::new();
        let mut r1 = ElementData::new(0);
        r1.world_point = Point::new(0.0, 0.0);
        r1.width = 40.0;
        r1.height = 20.0;
        r1.rotation = 0.5;
        let id1 = s.add_element(Element::Rectangle(Rectangle { data: r1 }));

        let mut r2 = ElementData::new(0);
        r2.world_point = Point::new(160.0, 80.0);
        r2.width = 40.0;
        r2.height = 20.0;
        let id2 = s.add_element(Element::Rectangle(Rectangle { data: r2 }));

        let id3 = s.add_element(Element::Line(Line {
            data: ElementData::new(0),
            points: vec![Point::new(0.0, 0.0), Point::new(100.0, 50.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
        }));

        let scene = leptos::create_rw_signal(s);
        let selected_ids = leptos::create_rw_signal(vec![id1, id2, id3]);
        let snap: Rc<dyn Fn()> = Rc::new(|| {});

        // Combined bounds: x in 0..200 (cx = 100), y in 0..100 (cy = 50).
        assert!(flip_selection(
            scene,
            selected_ids,
            FlipAxis::Horizontal,
            &snap
        ));
        let e1 = scene.with_untracked(|sc| sc.element_by_id(id1).unwrap());
        let e2 = scene.with_untracked(|sc| sc.element_by_id(id2).unwrap());
        assert!((e1.data().world_point.x - 160.0).abs() < 1e-9);
        assert!((e1.data().rotation + 0.5).abs() < 1e-9);
        assert!((e2.data().world_point.x - 0.0).abs() < 1e-9);

        let Element::Line(line) = scene.with_untracked(|sc| sc.element_by_id(id3).unwrap()) else {
            panic!("expected line");
        };
        assert!((line.points[0].x - 200.0).abs() < 1e-9);
        assert!((line.points[1].x - 100.0).abs() < 1e-9);

        // Flip vertically: e1 (y=0..20) moves to y=80..100, rotation flips back to +0.5.
        assert!(flip_selection(
            scene,
            selected_ids,
            FlipAxis::Vertical,
            &snap
        ));
        let e1 = scene.with_untracked(|sc| sc.element_by_id(id1).unwrap());
        assert!((e1.data().world_point.y - 80.0).abs() < 1e-9);
        assert!((e1.data().rotation - 0.5).abs() < 1e-9);

        runtime.dispose();
    }
}
