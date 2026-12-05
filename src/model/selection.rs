use super::{ElementId, Scene};
use std::collections::HashSet;

/// Keep only existing IDs, preserving the caller's order and removing duplicates.
pub fn normalize_ids(scene: &Scene, ids: &[ElementId]) -> Vec<ElementId> {
    let mut seen = HashSet::with_capacity(ids.len());
    ids.iter()
        .copied()
        .filter(|&id| scene.contains_element(id) && seen.insert(id))
        .collect()
}

/// Toggle a set of IDs in the current selection without introducing duplicates.
pub fn toggle_ids(current: &[ElementId], ids: &[ElementId]) -> Vec<ElementId> {
    if ids.is_empty() {
        return current.to_vec();
    }
    let mut flipped = HashSet::with_capacity(ids.len());
    let mut add_order = Vec::new();
    for &id in ids {
        if !flipped.remove(&id) {
            flipped.insert(id);
            add_order.push(id);
        }
    }
    let current_set: HashSet<ElementId> = current.iter().copied().collect();
    let mut out: Vec<ElementId> = current
        .iter()
        .copied()
        .filter(|id| !flipped.contains(id))
        .collect();
    let mut added = HashSet::new();
    for id in add_order {
        if flipped.contains(&id) && !current_set.contains(&id) && added.insert(id) {
            out.push(id);
        }
    }
    out
}

/// Expand group members and normalize the result in one operation.
pub fn expand_ids(scene: &Scene, ids: &[ElementId]) -> Vec<ElementId> {
    normalize_ids(scene, &scene.expand_to_groups(ids))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::elements::rect::Rectangle;
    use crate::model::ElementData;

    fn scene_with_three() -> Scene {
        let mut scene = Scene::new();
        for _ in 0..3 {
            scene.add_element(crate::model::Element::Rectangle(Rectangle {
                data: ElementData::new(0),
            }));
        }
        scene
    }

    #[test]
    fn normalize_ids_removes_missing_and_duplicate_ids() {
        let scene = scene_with_three();
        assert_eq!(normalize_ids(&scene, &[3, 99, 1, 3, 2]), vec![3, 1, 2]);
    }

    #[test]
    fn toggle_ids_preserves_order_and_toggles_each_id() {
        assert_eq!(toggle_ids(&[1, 3], &[3, 2]), vec![1, 2]);
    }

    #[test]
    fn expand_ids_returns_a_normalized_group_selection() {
        let mut scene = scene_with_three();
        scene.create_group(&[1, 2]);
        assert_eq!(expand_ids(&scene, &[2, 99, 2]), vec![1, 2]);
    }
}
