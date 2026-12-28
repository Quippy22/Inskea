use super::*;
use crate::model::elements::rect::Rectangle;
use crate::model::*;

fn scene_with_three() -> Scene {
    let mut s = Scene::new();
    for _ in 0..3 {
        s.add_element(Element::Rectangle(Rectangle {
            data: ElementData::new(0),
        }));
    }
    // Setup is not a user action.
    s.clear_pending();
    s
}

#[test]
fn expand_to_groups_expands_members() {
    let mut s = scene_with_three();
    s.create_group(&[1, 2]);
    assert_eq!(s.expand_to_groups(&[2]), vec![1, 2]);
    assert_eq!(s.expand_to_groups(&[1, 3]), vec![1, 2, 3]);
}

#[test]
fn create_group_needs_two_members() {
    let mut s = scene_with_three();
    s.create_group(&[1]);
    assert!(s.groups.is_empty());
    assert!(!s.selection_is_group(&[1]));
}

#[test]
fn create_group_dissolves_overlapping_groups() {
    let mut s = scene_with_three();
    s.create_group(&[1, 2]);
    s.create_group(&[2, 3]);
    assert_eq!(s.groups.len(), 1);
    assert_eq!(s.groups[0].members, vec![1, 2, 3]);
    assert_eq!(s.groups[0].id, 2);
    assert!(s.selection_is_group(&[1, 2, 3]));
}

#[test]
fn selection_is_group_requires_the_complete_group() {
    let mut s = scene_with_three();
    s.create_group(&[1, 2]);

    assert!(!s.selection_is_group(&[1]));
    assert!(s.selection_is_group(&[1, 2]));
    assert!(s.selection_is_group(&[2, 1]));
}

#[test]
fn group_ids_are_allocated_monotonically() {
    let mut s = scene_with_three();
    s.create_group(&[1, 2]);
    s.remove_groups_containing(&[1]);
    s.create_group(&[2, 3]);

    assert_eq!(s.groups.iter().map(|g| g.id).collect::<Vec<_>>(), vec![2]);
}

#[test]
fn ensure_group_ids_repairs_legacy_and_duplicate_ids() {
    let mut s = scene_with_three();
    s.groups = vec![
        Group {
            id: 0,
            members: vec![1, 2],
        },
        Group {
            id: 1,
            members: vec![2, 3],
        },
    ];

    s.ensure_group_ids();

    assert_eq!(s.groups[0].id, 1);
    assert_eq!(s.groups[1].id, 2);
    assert_eq!(s.next_group_id, 3);
}

#[test]
fn normalize_groups_removes_invalid_members_and_overlaps() {
    let mut s = scene_with_three();
    s.groups = vec![
        Group {
            id: 1,
            members: vec![3, 1, 1, 99],
        },
        Group {
            id: 2,
            members: vec![2, 3],
        },
    ];

    s.normalize_groups();

    assert_eq!(s.groups.len(), 1);
    assert_eq!(s.groups[0].members, vec![1, 3]);
}

#[test]
fn reorder_selection_moves_groups_as_atomic_blocks() {
    let mut s = scene_with_three();
    s.create_group(&[1, 2]);

    s.reorder_selection(&[1, 2], LayerOrder::Front);
    assert_eq!(
        s.elements().iter().map(Element::id).collect::<Vec<_>>(),
        vec![3, 1, 2]
    );

    s.reorder_selection(&[1], LayerOrder::Back);
    assert_eq!(
        s.elements().iter().map(Element::id).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
}

#[test]
fn ungroup_removes_membership_only() {
    let mut s = scene_with_three();
    s.create_group(&[1, 2]);
    let removed = s.remove_groups_containing(&[2]);
    assert_eq!(removed, vec![1, 2]);
    assert!(s.groups.is_empty());
    assert_eq!(s.elements().len(), 3);
}

#[test]
fn removing_member_drops_undersized_group() {
    let mut s = scene_with_three();
    s.create_group(&[1, 2]);
    s.remove_by_id(1);
    assert!(s.groups.is_empty());
    s.remove_by_id(2);
    assert_eq!(s.elements().len(), 1);
}

#[test]
fn old_scenes_default_to_no_groups() {
    let legacy = r#"{"elements":[],"next_id":1}"#;
    let s: Scene = serde_json::from_str(legacy).unwrap();
    assert!(s.groups.is_empty());
}

#[test]
fn visible_elements_culls_distant_chunks_and_keeps_origins() {
    let mut s = Scene::new();
    let mut near = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    near.data_mut().world_point = Point::new(10.0, 20.0);
    s.add_element(near);

    let mut far = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    far.data_mut().world_point = Point::new(10_000.0, 10_000.0);
    s.add_element(far);

    let visible = s.visible_elements(Rect::new(0.0, 0.0, 100.0, 100.0));
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].element.id(), 1);
    assert_eq!(
        visible[0].element.data().world_point.x + visible[0].origin.x,
        10.0
    );
    assert_eq!(
        visible[0].element.data().world_point.y + visible[0].origin.y,
        20.0
    );
}

#[test]
fn visible_elements_includes_oversized_shapes_outside_search_chunks() {
    let mut s = Scene::new();
    let mut wide = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    wide.data_mut().world_point = Point::new(-5000.0, 0.0);
    wide.data_mut().width = 5000.0;
    wide.data_mut().height = 100.0;
    s.add_element(wide);

    let visible = s.visible_elements(Rect::new(0.0, 0.0, 10.0, 10.0));
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].element.id(), 1);
}

#[test]
fn counts_elements_and_groups() {
    let s = scene_with_three();
    assert_eq!((s.element_count(), s.group_count()), (3, 0));

    let mut s = s;
    s.create_group(&[1, 2]);
    assert_eq!((s.element_count(), s.group_count()), (3, 1));
}

#[test]
fn has_elements_in_view_stops_at_the_view_edge() {
    let mut s = scene_with_three();
    assert!(!s.has_elements_in_view(Rect::new(1000.0, 1000.0, 10.0, 10.0)));

    {
        let mut element = s.element_by_id_mut(2).unwrap();
        element.data_mut().world_point = Point::new(1005.0, 1005.0);
    }

    assert!(s.has_elements_in_view(Rect::new(1000.0, 1000.0, 10.0, 10.0)));
}

#[test]
fn nearest_element_center_measures_distance_to_bounds() {
    let mut s = Scene::new();
    let mut wide = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    wide.data_mut().world_point = Point::new(0.0, 60.0);
    wide.data_mut().width = 1000.0;
    wide.data_mut().height = 20.0;
    s.add_element(wide);

    let mut distant = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    distant.data_mut().world_point = Point::new(0.0, 200.0);
    distant.data_mut().width = 10.0;
    distant.data_mut().height = 10.0;
    s.add_element(distant);

    // The wide shape's centre is far away, but its top edge is closest to
    // the point, so it wins over the shape whose centre is nearer.
    assert_eq!(
        s.nearest_element_center(Point::new(0.0, 0.0)),
        Some(Point::new(500.0, 70.0))
    );
}

#[test]
fn element_revision_tracks_only_the_written_element() {
    let mut s = scene_with_three();
    let first = s.element_revision(1).unwrap();
    let second = s.element_revision(2).unwrap();
    assert_ne!(first, second);

    {
        let mut element = s.element_by_id_mut(1).unwrap();
        element.data_mut().world_point.x += 10.0;
    }

    assert_ne!(s.element_revision(1), Some(first));
    assert_eq!(s.element_revision(2), Some(second));
    assert_eq!(s.element_revision(99), None);
}

#[test]
fn with_element_borrows_relative_geometry_and_its_origin() {
    let mut s = Scene::new();
    let mut element = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    element.data_mut().world_point = Point::new(1500.0, 20.0);
    s.add_element(element);

    let (x, origin_x) = s
        .with_element(1, |element, origin| {
            (element.data().world_point.x, origin.x)
        })
        .unwrap();
    assert!(origin_x > 0.0);
    assert_eq!(x + origin_x, 1500.0);
    assert!(s.with_element(99, |_, _| ()).is_none());
}

#[test]
fn binding_index_follows_rebinding_and_removal() {
    let mut s = Scene::new();
    let mut shape = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    shape.data_mut().world_point = Point::new(0.0, 0.0);
    s.add_element(shape);

    let line = Line::from_drag(
        Point::new(0.0, 0.0),
        Point::new(100.0, 0.0),
        Color::new(Color::WHITE),
        false,
    );
    let connector = Connector::from_line(
        line,
        ConnectorVariant::Direct,
        Some(ConnectionEnd::new(1, 0)),
        Some(ConnectionEnd::new(1, 4)),
    );
    s.add_element(connector.into());

    assert_eq!(s.connector_ids_bound_to(1), vec![2]);

    {
        let mut element = s.element_by_id_mut(2).unwrap();
        if let Element::Connector(connector) = &mut *element {
            connector.set_binding(false, None);
        }
    }
    assert_eq!(s.connector_ids_bound_to(1), vec![2]);

    {
        let mut element = s.element_by_id_mut(2).unwrap();
        if let Element::Connector(connector) = &mut *element {
            connector.set_binding(true, None);
        }
    }
    assert!(s.connector_ids_bound_to(1).is_empty());

    // Re-binding through a write updates the index again.
    {
        let mut element = s.element_by_id_mut(2).unwrap();
        if let Element::Connector(connector) = &mut *element {
            connector.set_binding(true, Some(ConnectionEnd::new(1, 2)));
        }
    }
    assert_eq!(s.connector_ids_bound_to(1), vec![2]);

    s.remove_by_id(2);
    assert!(s.connector_ids_bound_to(1).is_empty());
}

/// Cached bounds of a stored element, recomputed from its payload and
/// expressed in world space (the payload itself is chunk-relative).
fn measured_world_bounds(s: &Scene, id: ElementId) -> Rect {
    let (key, _) = *s.locations.get(&id).unwrap();
    let origin = chunk_origin(key);
    let element = s.stored_element(id).unwrap();
    let mut bounds = element_bounds(element);
    bounds.x += origin.x;
    bounds.y += origin.y;
    bounds
}

#[test]
fn translating_an_element_moves_payload_and_cached_bounds() {
    let mut s = scene_with_three();
    let before = s.element_by_id(1).unwrap();
    let before_revision = s.element_revision(1).unwrap();
    s.translate_element(1, 40.0, -25.0);

    let after = s.element_by_id(1).unwrap();
    assert!((after.data().world_point.x - (before.data().world_point.x + 40.0)).abs() < 1e-9);
    assert!((after.data().world_point.y - (before.data().world_point.y - 25.0)).abs() < 1e-9);
    assert_ne!(s.element_revision(1).unwrap(), before_revision);

    // The cached bounds must match what a fresh measurement would produce;
    // culling and hit testing read the cached copy.
    assert_eq!(
        s.stored_meta(1).unwrap().bounds,
        measured_world_bounds(&s, 1)
    );
}

#[test]
fn translating_across_a_chunk_moves_the_element_to_its_new_chunk() {
    let mut s = scene_with_three();
    s.translate_element(1, 5000.0, 3000.0);
    let meta = s.stored_meta(1).unwrap();
    assert_eq!(
        s.locations.get(&1).map(|&(key, _)| key),
        Some(chunk_of(meta.bounds.center()))
    );
    assert_eq!(
        s.stored_meta(1).unwrap().bounds,
        measured_world_bounds(&s, 1)
    );
    assert_eq!(s.element_count(), 3);
}

#[test]
fn scene_equality_compares_content_not_order_numbers() {
    let mut original = scene_with_three();
    // Give one element a sparse order value so a round trip has to
    // renumber it while keeping the same visual stack.
    original.reorder_selection(&[1], LayerOrder::Front);
    let json = serde_json::to_string(&original).unwrap();
    let restored: Scene = serde_json::from_str(&json).unwrap();
    assert_eq!(original, restored);

    original.reorder_selection(&[1], LayerOrder::Back);
    assert_ne!(original, restored);
}

#[test]
fn change_set_round_trips_a_moved_element() {
    let mut s = scene_with_three();
    let original = s.element_by_id(1).unwrap();
    {
        let mut element = s.element_by_id_mut(1).unwrap();
        element.data_mut().world_point.x += 9000.0;
    }
    let changes = s.seal_pending().expect("move should be recorded");
    assert_eq!(changes.elements.len(), 1);
    assert_eq!(changes.elements[0].id, 1);

    s.apply_change_set(&changes, false);
    assert_eq!(s.element_by_id(1), Some(original.clone()));

    s.apply_change_set(&changes, true);
    let moved = s.element_by_id(1).unwrap();
    assert_eq!(
        moved.data().world_point.x,
        original.data().world_point.x + 9000.0
    );
}

#[test]
fn change_set_restores_a_removed_element() {
    let mut s = scene_with_three();
    let original = s.element_by_id(2).unwrap();
    s.remove_by_id(2);

    let changes = s.seal_pending().expect("removal should be recorded");
    assert!(matches!(changes.elements[0].after, ElementSnapshot::Absent));

    s.apply_change_set(&changes, false);
    assert_eq!(s.element_by_id(2), Some(original));

    s.apply_change_set(&changes, true);
    assert!(s.element_by_id(2).is_none());
}

#[test]
fn change_set_restores_the_group_table() {
    let mut s = scene_with_three();
    s.create_group(&[1, 2]);

    let changes = s.seal_pending().expect("group should be recorded");
    assert!(changes.elements.is_empty());
    let groups = changes.groups.as_ref().expect("group change");
    assert_eq!(groups.after.len(), 1);

    s.apply_change_set(&changes, false);
    assert!(s.groups.is_empty());
    assert_eq!(s.next_group_id, groups.before_next_id);

    s.apply_change_set(&changes, true);
    assert_eq!(s.groups, groups.after);
    assert_eq!(s.next_group_id, groups.after_next_id);
}

#[test]
fn change_set_keeps_reorders_order_only() {
    let mut s = scene_with_three();
    s.reorder_selection(&[1], LayerOrder::Front);

    let changes = s.seal_pending().expect("reorder should be recorded");
    assert!(!changes.elements.is_empty());
    assert!(changes.elements.iter().all(|change| matches!(
        (&change.before, &change.after),
        (
            ElementSnapshot::Present { element: None, .. },
            ElementSnapshot::Present { element: None, .. }
        )
    )));

    s.apply_change_set(&changes, false);
    assert_eq!(
        s.elements().iter().map(Element::id).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );

    s.apply_change_set(&changes, true);
    assert_eq!(
        s.elements().iter().map(Element::id).collect::<Vec<_>>(),
        vec![2, 3, 1]
    );
}

#[test]
fn added_then_removed_element_leaves_no_history() {
    let mut s = Scene::new();
    s.add_element(Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    }));
    s.remove_by_id(1);

    assert!(s.seal_pending().is_none());
    assert!(s.elements().is_empty());
}

#[test]
fn change_set_rewinds_the_id_allocator_for_adds() {
    let mut s = Scene::new();
    s.add_element(Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    }));
    assert_eq!(s.next_id, 2);

    let changes = s.seal_pending().expect("add should be recorded");
    assert_eq!(
        changes
            .next_id
            .as_ref()
            .map(|change| (change.before, change.after)),
        Some((1, 2))
    );

    s.apply_change_set(&changes, false);
    assert_eq!(s.next_id, 1);
    assert!(s.elements().is_empty());

    s.apply_change_set(&changes, true);
    assert_eq!(s.next_id, 2);
    assert_eq!(s.elements().len(), 1);
}

#[test]
fn change_set_coalesces_repeated_moves_of_one_element() {
    let mut s = scene_with_three();
    let original = s.element_by_id(1).unwrap();
    for dx in [1.0, 2.0, 3.0] {
        let mut element = s.element_by_id_mut(1).unwrap();
        element.data_mut().world_point.x += dx;
    }

    let changes = s.seal_pending().expect("moves should be recorded");
    assert_eq!(changes.elements.len(), 1);

    s.apply_change_set(&changes, false);
    assert_eq!(s.element_by_id(1), Some(original));
}

#[test]
fn sealed_change_sets_compose_for_undo_and_redo() {
    let mut s = scene_with_three();
    let original = s.element_by_id(1).unwrap();
    {
        let mut element = s.element_by_id_mut(1).unwrap();
        element.data_mut().world_point.x += 5000.0;
    }
    let move_changes = s.seal_pending().expect("move should be recorded");
    let moved = s.element_by_id(1).unwrap();

    s.add_element(Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    }));
    let add_changes = s.seal_pending().expect("add should be recorded");
    let added_id = 4;

    s.apply_change_set(&add_changes, false);
    s.apply_change_set(&move_changes, false);
    assert_eq!(s.element_by_id(1), Some(original));
    assert!(s.element_by_id(added_id).is_none());
    assert_eq!(s.next_id, 4);

    s.apply_change_set(&move_changes, true);
    s.apply_change_set(&add_changes, true);
    assert_eq!(s.element_by_id(1), Some(moved));
    assert!(s.element_by_id(added_id).is_some());
    assert_eq!(s.next_id, 5);
}

#[test]
fn change_set_undo_restores_grouped_element_and_membership() {
    let mut s = scene_with_three();
    s.create_group(&[1, 2]);
    s.seal_pending().expect("group should be recorded");
    let groups = s.groups.clone();
    let original = s.element_by_id(1).unwrap();

    s.remove_by_id(1);
    let changes = s.seal_pending().expect("removal should be recorded");
    assert!(changes.groups.is_some());

    s.apply_change_set(&changes, false);
    assert_eq!(s.element_by_id(1), Some(original));
    assert_eq!(s.groups, groups);

    s.apply_change_set(&changes, true);
    assert!(s.element_by_id(1).is_none());
    assert!(s.groups.is_empty());
}

#[test]
fn unchanged_element_guard_leaves_no_history() {
    let mut s = scene_with_three();
    let _ = s.element_by_id_mut(1).unwrap();
    assert!(s.seal_pending().is_none());
}

fn connector_scene() -> Scene {
    let mut s = Scene::new();
    let mut rd = ElementData::new(0);
    rd.world_point = Point::new(0.0, 0.0);
    rd.width = 100.0;
    rd.height = 100.0;
    s.add_element(Element::Rectangle(Rectangle { data: rd }));

    let corner = connector::connection_points(&s.element_by_id(1).unwrap()).unwrap()[2];
    s.add_element(
        Connector {
            data: ElementData::new(0),
            points: vec![corner, Point::new(300.0, 0.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Direct,
            start_binding: Some(ConnectionEnd::new(1, 2)),
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
            label_position: 0.5,
        }
        .into(),
    );
    s.clear_pending();
    s
}

#[test]
fn moving_a_shape_refreshes_its_bound_connector() {
    let mut s = connector_scene();
    if let Some(mut shape) = s.element_by_id_mut(1) {
        shape.offset(50.0, 20.0);
    }

    let Some(Element::Connector(connector)) = s.element_by_id(2) else {
        panic!("expected connector");
    };
    assert_eq!(connector.points[0], Point::new(150.0, 20.0));
    assert_eq!(connector.points[1], Point::new(300.0, 0.0));
}

#[test]
fn deleting_a_shape_detaches_its_connector() {
    let mut s = connector_scene();
    s.remove_elements(&[1]);

    let Some(Element::Connector(connector)) = s.element_by_id(2) else {
        panic!("connector should survive");
    };
    assert_eq!(connector.start_binding, None);
    assert_eq!(connector.points[0], Point::new(100.0, 0.0));
}

#[test]
fn undo_restores_shape_position_and_connector_together() {
    let mut s = connector_scene();
    if let Some(mut shape) = s.element_by_id_mut(1) {
        shape.offset(50.0, 20.0);
    }
    let changes = s.seal_pending().expect("move should be recorded");

    s.apply_change_set(&changes, false);
    let Some(Element::Connector(connector)) = s.element_by_id(2) else {
        panic!("expected connector");
    };
    assert_eq!(connector.points[0], Point::new(100.0, 0.0));
}

/// A connector between two shapes holds one endpoint on each. Moving one
/// shape must not drag the other endpoint onto the shape that moved.
#[test]
fn moving_one_shape_leaves_the_other_end_on_its_own_shape() {
    let mut s = Scene::new();
    for x in [0.0, 400.0] {
        let mut rd = ElementData::new(0);
        rd.world_point = Point::new(x, 0.0);
        rd.width = 100.0;
        rd.height = 100.0;
        s.add_element(Element::Rectangle(Rectangle { data: rd }));
    }
    let a = connector::connection_points(&s.element_by_id(1).unwrap()).unwrap();
    let b = connector::connection_points(&s.element_by_id(2).unwrap()).unwrap();
    s.add_element(
        Connector {
            data: ElementData::new(0),
            points: vec![a[5], b[3]].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Direct,
            start_binding: Some(ConnectionEnd::new(1, 5)),
            end_binding: Some(ConnectionEnd::new(2, 3)),
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
            label_position: 0.5,
        }
        .into(),
    );
    s.clear_pending();

    if let Some(mut shape) = s.element_by_id_mut(1) {
        shape.offset(50.0, 60.0);
    }
    s.refresh_connectors_for(1);

    let Some(Element::Connector(connector)) = s.element_by_id(3) else {
        panic!("expected connector");
    };
    assert_eq!(connector.points[0], Point::new(150.0, 110.0));
    assert_eq!(connector.points[1], Point::new(400.0, 50.0));
}

#[test]
fn interior_of_shapes_and_images_does_not_force_connection_binding() {
    use crate::model::Image;
    use std::sync::Arc;

    let mut s = Scene::new();
    let mut rd = ElementData::new(0);
    rd.world_point = Point::new(0.0, 0.0);
    rd.width = 240.0;
    rd.height = 180.0;
    s.add_element(Element::Rectangle(Rectangle { data: rd }));

    // Clicking inside the rectangle away from perimeter handles stays unbound so
    // users can draw arrows and lines freely inside it.
    assert!(s
        .bind_connection(Point::new(80.0, 60.0), 14.0, None)
        .is_none());
    // Center of a large container rectangle also stays unbound.
    assert!(s
        .bind_connection(Point::new(120.0, 90.0), 14.0, None)
        .is_none());

    // Aiming near a perimeter midpoint still binds cleanly.
    let (point, binding) = s
        .bind_connection(Point::new(122.0, 5.0), 14.0, None)
        .expect("nearby edge midpoint should bind");
    assert_eq!(binding, ConnectionEnd::new(1, 1));
    assert_eq!(point, Point::new(120.0, 0.0));

    // Image interior (including exact center) never hijacks lines/arrows, while
    // perimeter handles still attach when aimed at.
    let mut img_data = ElementData::new(0);
    img_data.world_point = Point::new(400.0, 0.0);
    img_data.width = 300.0;
    img_data.height = 200.0;
    s.add_element(Element::Image(Image {
        data: img_data,
        src: Arc::from("data:image/png;base64,iVBORw0KGgo="),
        crop: None,
        lock_aspect: true,
    }));

    assert!(s
        .bind_connection(Point::new(550.0, 100.0), 14.0, None)
        .is_none());
    assert!(s
        .bind_connection(Point::new(460.0, 70.0), 14.0, None)
        .is_none());
    let (img_edge, img_binding) = s
        .bind_connection(Point::new(404.0, 100.0), 14.0, None)
        .expect("image left midpoint should still snap within threshold");
    assert_eq!(img_binding, ConnectionEnd::new(2, 3));
    assert_eq!(img_edge, Point::new(400.0, 100.0));
}

#[test]
fn hovering_near_a_shape_edge_shows_guide_and_highlights_only_within_snap_radius() {
    let mut s = Scene::new();
    let mut rd = ElementData::new(0);
    rd.world_point = Point::new(0.0, 0.0);
    rd.width = 200.0;
    rd.height = 200.0;
    s.add_element(Element::Rectangle(Rectangle { data: rd }));

    // Deep inside the rectangle: no guide dots cluttering the interior.
    assert!(s
        .connection_guide_at(Point::new(100.0, 100.0), 14.0)
        .is_none());

    // Approaching a corner (outside snap radius, inside preview radius): hollow dots, no highlight.
    let (id, points, highlight) = s
        .connection_guide_at(Point::new(22.0, 10.0), 14.0)
        .expect("approaching a handle should show guide dots");
    assert_eq!(id, 1);
    assert_eq!(points.len(), 8);
    assert_eq!(highlight, None);

    // Inside snap radius of top-left corner: dot highlights solid.
    let (_, _, active_highlight) = s
        .connection_guide_at(Point::new(4.0, 5.0), 14.0)
        .expect("within snap radius should highlight handle");
    assert_eq!(active_highlight, Some(0));
}

#[test]
fn a_bound_connector_keeps_its_world_position_across_chunks() {
    let mut s = Scene::new();
    let mut rd = ElementData::new(0);
    rd.world_point = Point::new(-2048.0, -2048.0);
    rd.width = 100.0;
    rd.height = 100.0;
    s.add_element(Element::Rectangle(Rectangle { data: rd }));

    let anchor = connector::connection_points(&s.element_by_id(1).unwrap()).unwrap()[5];
    s.add_element(
        Connector {
            data: ElementData::new(0),
            points: vec![anchor, Point::new(-1800.0, -1998.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Direct,
            start_binding: Some(ConnectionEnd::new(1, 5)),
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
            label_position: 0.5,
        }
        .into(),
    );

    let view = Rect::new(-4000.0, -4000.0, 8000.0, 8000.0);
    let visible = s.visible_elements(view);
    let element = visible
        .iter()
        .find(|visible| visible.element.id() == 2)
        .expect("connector should be visible");
    let Element::Connector(connector) = element.element else {
        panic!("expected connector");
    };
    // Rendering translates the stored geometry by the chunk origin, so the
    // held endpoint has to be stored in the same space as the other one.
    assert_eq!(
        connector.points[0].x + element.origin.x,
        anchor.x,
        "bound endpoint must not be displaced by the chunk origin"
    );
    assert_eq!(connector.points[0].y + element.origin.y, anchor.y);
    assert_eq!(connector.points[1].x + element.origin.x, -1800.0);
    assert_eq!(connector.points[1].y + element.origin.y, -1998.0);
}

#[test]
fn connector_binds_to_chart_data_point_and_tracks_value_changes() {
    use crate::model::elements::chart::{Chart, ChartKind};
    use crate::model::Color;

    let mut s = Scene::new();
    let chart = Chart::new_at(
        Point::new(200.0, 150.0),
        ChartKind::Bar,
        Color::new(Color::WHITE),
    );
    let handles = chart.value_handles();
    assert_eq!(handles.len(), 4);
    let bar_1_peak = handles[1].1;
    s.add_element(chart.into());

    // Snap a connector directly onto the 2nd bar's peak (point index 9 + 1 = 10)
    let (snapped, binding) = s
        .bind_connection(
            Point::new(bar_1_peak.x + 2.0, bar_1_peak.y - 1.0),
            14.0,
            None,
        )
        .expect("should snap to bar peak");
    assert_eq!(binding, ConnectionEnd::new(1, 10));
    assert_eq!(snapped, bar_1_peak);

    s.add_element(
        Connector {
            data: ElementData::new(0),
            points: vec![snapped, Point::new(500.0, 50.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Curved,
            start_binding: Some(binding),
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
            label_position: 0.5,
        }
        .into(),
    );

    // Change the 2nd bar's value and refresh connectors
    let new_peak = {
        let mut el = s.element_by_id_mut(1).unwrap();
        let Element::Chart(c) = &mut *el else {
            panic!("expected chart");
        };
        c.items[1].value = 30.0;
        c.value_handles()[1].1
    };
    assert_ne!(new_peak.y, bar_1_peak.y);
    s.refresh_connectors_for(1);

    let Some(Element::Connector(conn)) = s.element_by_id(2) else {
        panic!("expected connector");
    };
    assert_eq!(conn.points[0], new_peak);
}

#[test]
fn doubly_bound_connectors_only_returns_unselected_connectors_bound_at_both_ends() {
    let mut s = Scene::new();
    for x in [0.0, 200.0, 400.0] {
        let mut rd = ElementData::new(0);
        rd.world_point = Point::new(x, 0.0);
        rd.width = 100.0;
        rd.height = 100.0;
        s.add_element(Element::Rectangle(Rectangle { data: rd }));
    }
    // Connector 4: bound to shapes 1 & 2 (both selected)
    let mut c12 = Connector::new(
        Point::new(100.0, 50.0),
        Point::new(200.0, 50.0),
        crate::model::Color::new(crate::model::Color::WHITE),
        ConnectorVariant::Straight,
    );
    c12.start_binding = Some(ConnectionEnd::new(1, 5));
    c12.end_binding = Some(ConnectionEnd::new(2, 3));
    s.add_element(c12.into());

    // Connector 5: bound to shapes 2 & 3 (only one end selected)
    let mut c23 = Connector::new(
        Point::new(300.0, 50.0),
        Point::new(400.0, 50.0),
        crate::model::Color::new(crate::model::Color::WHITE),
        ConnectorVariant::Straight,
    );
    c23.start_binding = Some(ConnectionEnd::new(2, 5));
    c23.end_binding = Some(ConnectionEnd::new(3, 3));
    s.add_element(c23.into());

    let found: Vec<ElementId> = s
        .doubly_bound_connectors(&[1, 2])
        .into_iter()
        .map(|el| el.id())
        .collect();
    assert_eq!(found, vec![4]);

    // When the connector itself is already in `ids`, it is not duplicated.
    assert!(s.doubly_bound_connectors(&[1, 2, 4]).is_empty());
}

#[test]
fn frame_ordering_rename_and_reorder() {
    use crate::model::elements::frame::{Frame, FrameOrientation, FramePreset};

    let mut s = Scene::new();
    for i in 0..3 {
        let mut f = Frame::from_drag(
            Point::new(i as f64 * 900.0, 0.0),
            Point::new(i as f64 * 900.0 + 400.0, 300.0),
            Color::new(Color::WHITE),
            false,
        );
        f.apply_preset(FramePreset::A4, FrameOrientation::Portrait);
        s.add_element(f.into());
    }

    let frames = s.frames_ordered();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].name, "Frame 1");
    assert_eq!(frames[1].name, "Frame 2");
    assert_eq!(frames[2].name, "Frame 3");
    assert_eq!(frames[0].frame_order, 1);
    assert_eq!(frames[1].frame_order, 2);
    assert_eq!(frames[2].frame_order, 3);

    // Rename Frame 2 -> "Cover Page"
    s.rename_frame(frames[1].data.id, "Cover Page");
    // Move "Cover Page" (id 2) to index 0
    s.reorder_frame(frames[1].data.id, 0);

    let reordered = s.frames_ordered();
    assert_eq!(reordered[0].name, "Cover Page");
    assert_eq!(reordered[0].frame_order, 1);
    assert_eq!(reordered[1].name, "Frame 1");
    assert_eq!(reordered[1].frame_order, 2);
    assert_eq!(reordered[2].name, "Frame 3");
    assert_eq!(reordered[2].frame_order, 3);
}

#[test]
fn new_frames_start_at_farthest_back_layer() {
    use crate::model::elements::frame::Frame;

    let mut s = Scene::new();
    let r1 = Rectangle::from_drag(
        Point::new(10.0, 10.0),
        Point::new(100.0, 100.0),
        Color::default(),
        false,
    );
    let r2 = Rectangle::from_drag(
        Point::new(20.0, 20.0),
        Point::new(120.0, 120.0),
        Color::default(),
        false,
    );
    s.add_element(Element::Rectangle(r1));
    s.add_element(Element::Rectangle(r2));

    let frame = Frame::from_drag(
        Point::new(0.0, 0.0),
        Point::new(300.0, 300.0),
        Color::default(),
        false,
    );
    s.add_element(frame.into());

    let ordered = s.elements();
    assert_eq!(ordered.len(), 3);
    assert_eq!(
        ordered[0].id(),
        3,
        "Frame should be at the farthest back layer"
    );
    assert_eq!(ordered[1].id(), 1);
    assert_eq!(ordered[2].id(), 2);
}

#[test]
fn visible_elements_into_reuses_buffer_and_dedups_oversized_in_range() {
    let mut s = Scene::new();
    let mut wide = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    wide.data_mut().world_point = Point::new(0.0, 0.0);
    wide.data_mut().width = 2500.0;
    wide.data_mut().height = 50.0;
    s.add_element(wide);

    let mut small = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    small.data_mut().world_point = Point::new(100.0, 100.0);
    small.data_mut().width = 40.0;
    small.data_mut().height = 40.0;
    s.add_element(small);

    let mut buf = Vec::new();
    // View covers the oversized shape's home chunk as well as the small one.
    s.visible_elements_into(Rect::new(0.0, 0.0, 2500.0, 200.0), &mut buf);
    assert_eq!(buf.len(), 2);
    assert_eq!(buf[0].element.id(), 1);
    assert_eq!(buf[1].element.id(), 2);

    // Reusing the buffer for a narrower view clears previous entries.
    s.visible_elements_into(Rect::new(2200.0, 0.0, 100.0, 100.0), &mut buf);
    assert_eq!(buf.len(), 1);
    assert_eq!(buf[0].element.id(), 1);
}

#[test]
fn chunk_bounds_stay_tight_after_translate_and_remove() {
    let mut s = Scene::new();
    let mut a = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    a.data_mut().world_point = Point::new(10.0, 10.0);
    a.data_mut().width = 20.0;
    a.data_mut().height = 20.0;
    s.add_element(a);

    let mut b = Element::Rectangle(Rectangle {
        data: ElementData::new(0),
    });
    b.data_mut().world_point = Point::new(400.0, 400.0);
    b.data_mut().width = 20.0;
    b.data_mut().height = 20.0;
    s.add_element(b);

    s.translate_element(2, 100.0, 100.0);
    assert!(s.has_elements_in_view(Rect::new(505.0, 505.0, 10.0, 10.0)));
    assert!(!s.has_elements_in_view(Rect::new(405.0, 405.0, 10.0, 10.0)));

    s.remove_by_id(2);
    assert!(!s.has_elements_in_view(Rect::new(505.0, 505.0, 10.0, 10.0)));
    assert_eq!(
        s.nearest_element_center(Point::new(500.0, 500.0)),
        Some(Point::new(20.0, 20.0))
    );
}

#[test]
fn spatial_hit_test_marquee_and_point_queries_match_full_scene() {
    use crate::model::elements::frame::Frame;
    use crate::model::elements::FromDrag;

    let mut s = Scene::new();
    let mut back = Rectangle::from_drag(
        Point::new(10.0, 10.0),
        Point::new(110.0, 110.0),
        Color::default(),
        false,
    );
    back.data.style.fill_color = Some(Color::new(Color::WHITE));
    s.add_element(Element::Rectangle(back));

    let mut front = Rectangle::from_drag(
        Point::new(40.0, 40.0),
        Point::new(140.0, 140.0),
        Color::default(),
        false,
    );
    front.data.style.fill_color = Some(Color::new(Color::BLUE));
    s.add_element(Element::Rectangle(front));

    let mut far = Rectangle::from_drag(
        Point::new(5000.0, 5000.0),
        Point::new(5050.0, 5050.0),
        Color::default(),
        false,
    );
    far.data.style.fill_color = Some(Color::new(Color::WHITE));
    s.add_element(Element::Rectangle(far));

    let mut frame = Frame::from_drag(
        Point::new(300.0, 300.0),
        Point::new(500.0, 500.0),
        Color::default(),
        false,
    );
    frame.name = "Artboard".to_string();
    s.add_element(frame.into());

    // Overlap hits frontmost element (id 2).
    assert_eq!(s.hit_test_topmost(Point::new(60.0, 60.0), 6.0), Some(2));
    // Frame header badge sits above frame.y (300 - 15 = 285).
    assert_eq!(s.hit_test_topmost(Point::new(320.0, 285.0), 6.0), Some(4));
    // Empty space misses.
    assert_eq!(s.hit_test_topmost(Point::new(2000.0, 2000.0), 6.0), None);

    assert!(s.point_inside_any_element(Point::new(5010.0, 5010.0), 6.0));
    assert!(!s.point_inside_any_element(Point::new(2000.0, 2000.0), 6.0));

    // Marquee containing only `back` and `front` (not `far` or `frame`).
    assert_eq!(
        s.elements_contained_in(Rect::new(0.0, 0.0, 200.0, 200.0)),
        vec![1, 2]
    );
    // Marquee partially overlapping `back` excludes it.
    assert_eq!(
        s.elements_contained_in(Rect::new(20.0, 20.0, 150.0, 150.0)),
        vec![2]
    );
}

#[test]
fn zero_clone_scene_serialize_matches_materialized_elements_across_chunks() {
    use crate::model::elements::text::WrappedText;

    let mut scene = Scene::new();

    // Place all 9 element variants across non-zero (positive & negative) chunks
    // plus chunk (0, 0) so both the direct-ref and translated-ref paths run.
    let mut rect_data = ElementData::new(0);
    rect_data.world_point = Point::new(2500.0, -1800.0);
    rect_data.width = 120.0;
    rect_data.height = 60.0;
    rect_data.embedded_text = Some(Box::new(EmbeddedText::new(
        Color::new(Color::WHITE),
        16.0,
        120.0,
        60.0,
    )));
    scene.add_element(Element::Rectangle(Rectangle { data: rect_data }));

    let mut ellipse_data = ElementData::new(0);
    ellipse_data.world_point = Point::new(-3100.0, 2200.0);
    scene.add_element(Element::Ellipse(Ellipse { data: ellipse_data }));

    let mut line_data = ElementData::new(0);
    line_data.world_point = Point::new(1500.0, 1500.0);
    scene.add_element(Element::Line(Line {
        data: line_data,
        points: vec![Point::new(1500.0, 1500.0), Point::new(1750.0, 1620.0)].into_boxed_slice(),
        line_style: LineStyle::default(),
    }));

    // Connector with all optional fields populated in a non-zero chunk, pinned to rect 1.
    let rect_anchor = connector::connection_points(&scene.element_by_id(1).unwrap()).unwrap()[4];
    scene.add_element(
        Connector {
            data: ElementData {
                world_point: rect_anchor,
                ..ElementData::new(0)
            },
            points: vec![
                rect_anchor,
                Point::new(rect_anchor.x + 200.0, rect_anchor.y + 150.0),
            ]
            .into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Straight,
            start_binding: Some(ConnectionEnd::new(1, 4)),
            end_binding: None,
            curve_bend: Some(0.25),
            elbow_split: Some(0.5),
            elbow_bends: vec![Point::new(0.25, 0.0), Point::new(0.25, 0.5)],
            elbow_angle: 0.75,
            label_position: 0.5,
        }
        .into(),
    );

    // Connector with default/empty optional fields in a non-zero chunk (exercises skip_serializing_if).
    scene.add_element(
        Connector {
            data: ElementData {
                world_point: Point::new(4200.0, 4200.0),
                ..ElementData::new(0)
            },
            points: vec![Point::new(4200.0, 4200.0), Point::new(4300.0, 4250.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Direct,
            start_binding: None,
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
            label_position: 0.5,
        }
        .into(),
    );

    let mut text_data = ElementData::new(0);
    text_data.world_point = Point::new(2100.0, 3400.0);
    scene.add_element(
        Text {
            data: text_data,
            wrapped: WrappedText::new("chunk text"),
            align: TextAlign::Center,
        }
        .into(),
    );

    let mut freehand_data = ElementData::new(0);
    freehand_data.world_point = Point::new(-1600.0, 1200.0);
    scene.add_element(Element::Freehand(Freehand {
        data: freehand_data,
        points: vec![
            Point::new(-1600.0, 1200.0),
            Point::new(-1550.0, 1240.0),
            Point::new(-1500.0, 1210.0),
        ],
    }));

    scene.add_element(Element::Image(Image::new(
        "data:image/svg+xml;base64,PHN2Zy8+".into(),
        100.0,
        80.0,
        Point::new(3200.0, -2400.0),
    )));

    let mut chart_named = Chart::new_at(
        Point::new(-4000.0, -3500.0),
        ChartKind::Donut,
        Color::new(Color::WHITE),
    );
    chart_named.title = "Metrics".into();
    scene.add_element(chart_named.into());

    // Chart with empty title in a non-zero chunk (exercises skip_serializing_if = "str::is_empty").
    let chart_untitled = Chart::new_at(
        Point::new(3600.0, 3600.0),
        ChartKind::Bar,
        Color::new(Color::WHITE),
    );
    scene.add_element(chart_untitled.into());

    let mut frame = Frame::from_drag(
        Point::new(2050.0, 2050.0),
        Point::new(2400.0, 2300.0),
        Color::default(),
        false,
    );
    frame.name = "Far Frame".into();
    scene.add_element(frame.into());

    // Origin chunk (0, 0) element to cover the zero-origin fast path too.
    let mut origin_rect = ElementData::new(0);
    origin_rect.world_point = Point::new(10.0, 20.0);
    scene.add_element(Element::Rectangle(Rectangle { data: origin_rect }));

    // Reorder one element so serialization z-order is tested too.
    scene.reorder_selection(&[1], LayerOrder::Front);

    #[derive(Serialize)]
    struct ExpectedSceneFile<'a> {
        elements: Vec<Element>,
        next_id: u64,
        groups: &'a [Group],
        next_group_id: GroupId,
        #[serde(skip_serializing_if = "<[Snippet]>::is_empty")]
        catalogue: &'a [Snippet],
    }

    let expected = serde_json::to_string_pretty(&ExpectedSceneFile {
        elements: scene.elements(),
        next_id: scene.next_id,
        groups: &scene.groups,
        next_group_id: scene.next_group_id,
        catalogue: &scene.catalogue,
    })
    .unwrap();
    let actual = serde_json::to_string_pretty(&scene).unwrap();
    assert_eq!(actual, expected);

    let round_tripped: Scene = serde_json::from_str(&actual).unwrap();
    assert_eq!(round_tripped, scene);
}

#[test]
fn seal_pending_adding_frame_records_order_only_for_existing_elements_and_round_trips() {
    use crate::model::elements::frame::Frame;

    let mut s = scene_with_three();
    let original_elements = s.elements();

    let frame = Frame::from_drag(
        Point::new(0.0, 0.0),
        Point::new(400.0, 300.0),
        Color::default(),
        false,
    );
    let frame_id = s.add_element(frame.into());
    let changes = s.seal_pending().expect("adding frame should seal changes");

    // Existing elements (1, 2, 3) were only reordered, so their snapshots must be order-only.
    for change in &changes.elements {
        if change.id != frame_id {
            assert!(
                matches!(
                    (&change.before, &change.after),
                    (
                        ElementSnapshot::Present { element: None, .. },
                        ElementSnapshot::Present { element: None, .. }
                    )
                ),
                "existing element {} should remain order-only: {:?}",
                change.id,
                change
            );
        }
    }

    assert_eq!(
        s.elements().iter().map(Element::id).collect::<Vec<_>>(),
        vec![frame_id, 1, 2, 3]
    );

    // Undo removes the frame and restores exact original elements and z-order.
    s.apply_change_set(&changes, false);
    assert_eq!(s.elements(), original_elements);

    // Redo puts the frame back behind the original elements without corrupting them.
    s.apply_change_set(&changes, true);
    let redone = s.elements();
    assert_eq!(
        redone.iter().map(Element::id).collect::<Vec<_>>(),
        vec![frame_id, 1, 2, 3]
    );
    assert_eq!(&redone[1..], original_elements.as_slice());
}

#[test]
fn next_frame_number_handles_gaps_case_unicode_and_large_counts() {
    use crate::model::elements::frame::{Frame, FrameOrientation, FramePreset};

    let make_frame = |name: &str| {
        Frame {
            data: ElementData::new(0),
            name: name.to_string(),
            preset: FramePreset::Freehand,
            orientation: FrameOrientation::Portrait,
            frame_order: 0,
        }
        .into()
    };

    let mut s = Scene::new();
    assert_eq!(s.next_frame_number(), 1);

    // Non-canonical names (leading zeros, unicode, sign) must not collide or panic.
    s.add_element(make_frame("frame 1"));
    s.add_element(make_frame("FRAME 3"));
    s.add_element(make_frame("Frame 04"));
    s.add_element(make_frame("Främe 5"));
    // 4 frames exist -> starts at 5; "Främe 5" does not match "Frame 5" -> returns 5.
    assert_eq!(s.next_frame_number(), 5);

    // Adding "Frame 5" fills 5 so the next number skips to 6.
    s.add_element(make_frame("Frame 5"));
    // 5 frames exist -> starts at 6 -> unused.
    assert_eq!(s.next_frame_number(), 6);

    // Gap filling: 5 frames exist, if "Frame 7" is taken, next is 6; once 6 is taken, skips 7 -> 8.
    s.add_element(make_frame("Frame 7"));
    // Now 6 frames exist -> starts at 7 (taken) -> returns 8.
    assert_eq!(s.next_frame_number(), 8);

    // Large count: adding 400 unnamed frames assigns unique sequential names without quadratic blowup.
    let mut big = Scene::new();
    for expected in 1..=400u32 {
        let id = big.add_element(make_frame(""));
        let Some(Element::Frame(f)) = big.element_by_id(id) else {
            panic!("expected frame");
        };
        assert_eq!(f.name, format!("Frame {expected}"));
    }
    assert_eq!(big.next_frame_number(), 401);
}

#[test]
fn sync_all_connectors_skips_unchanged_and_updates_moved_or_orphaned() {
    let mut s = Scene::new();
    for x in [0.0, 2500.0] {
        let mut rd = ElementData::new(0);
        rd.world_point = Point::new(x, 0.0);
        rd.width = 100.0;
        rd.height = 100.0;
        s.add_element(Element::Rectangle(Rectangle { data: rd }));
    }
    let p1 = connector::connection_points(&s.element_by_id(1).unwrap()).unwrap()[5];
    let p2 = connector::connection_points(&s.element_by_id(2).unwrap()).unwrap()[3];

    // Connector 3: already accurately pinned to shapes 1 and 2 across chunks.
    let mut pinned = Connector::new(p1, p2, Color::new(Color::WHITE), ConnectorVariant::Direct);
    pinned.start_binding = Some(ConnectionEnd::new(1, 5));
    pinned.end_binding = Some(ConnectionEnd::new(2, 3));
    let pinned_id = s.add_element(pinned.into());

    // Connector 4: bound to shape 1 (stale endpoint) and missing shape 999.
    let mut stale = Connector::new(
        Point::new(0.0, 0.0),
        Point::new(50.0, 50.0),
        Color::new(Color::WHITE),
        ConnectorVariant::Direct,
    );
    stale.start_binding = Some(ConnectionEnd::new(1, 5));
    stale.end_binding = Some(ConnectionEnd::new(999, 0));
    let stale_id = s.add_element(stale.into());

    let pinned_rev_before = s.element_revision(pinned_id);
    let stale_rev_before = s.element_revision(stale_id);

    s.sync_all_connectors();

    // Untouched connector must not be rewritten.
    assert_eq!(s.element_revision(pinned_id), pinned_rev_before);
    // Stale connector is repinned on start and detached on missing end.
    assert_ne!(s.element_revision(stale_id), stale_rev_before);
    let Some(Element::Connector(synced)) = s.element_by_id(stale_id) else {
        panic!("expected connector");
    };
    assert_eq!(synced.points[0], p1);
    assert_eq!(synced.start_binding, Some(ConnectionEnd::new(1, 5)));
    assert_eq!(synced.end_binding, None);

    // Multi-chunk doubly_bound_connectors translates stored coordinates back to world space.
    let doubly = s.doubly_bound_connectors(&[1, 2]);
    assert_eq!(doubly.len(), 1);
    let Element::Connector(ref c) = doubly[0] else {
        panic!("expected connector");
    };
    assert_eq!(c.data.id, pinned_id);
    assert_eq!(c.points[0], p1);
    assert_eq!(c.points[1], p2);

    // Removing both shapes in one batch detaches both ends cleanly.
    s.remove_elements(&[1, 2]);
    let Some(Element::Connector(detached)) = s.element_by_id(pinned_id) else {
        panic!("expected surviving connector");
    };
    assert_eq!(detached.start_binding, None);
    assert_eq!(detached.end_binding, None);
}

#[test]
fn scene_baseline_detects_edits_and_clears_on_undo_or_round_trip() {
    use crate::catalogue::Snippet;

    let mut s = scene_with_three();
    let base = SceneBaseline::capture(&s);
    assert!(!base.is_dirty(&s));

    // Geometry edit + seal + undo restores clean state even though mutation_version advanced.
    s.clear_pending();
    s.translate_element(1, 2500.0, -1800.0);
    assert!(base.is_dirty(&s));
    let changes = s.seal_pending().expect("move recorded");
    s.apply_change_set(&changes, false);
    assert!(!base.is_dirty(&s));

    // Group mutation marks dirty; undoing restores clean state.
    s.create_group(&[1, 2]);
    assert!(base.is_dirty(&s));
    let grp_changes = s.seal_pending().expect("group recorded");
    s.apply_change_set(&grp_changes, false);
    assert!(!base.is_dirty(&s));

    // Local snippet mutation marks dirty; removing restores clean state.
    s.add_snippet(Snippet::new("s1", "Box", Vec::new(), Vec::new()));
    assert!(base.is_dirty(&s));
    s.remove_snippet("s1");
    assert!(!base.is_dirty(&s));

    // Round-trip through JSON produces an identical digest across fresh render generations.
    let saved = serde_json::to_string(&s).unwrap();
    let loaded: Scene = serde_json::from_str(&saved).unwrap();
    assert!(!base.is_dirty(&loaded));
}

#[test]
fn move_drag_uses_box_pos_snapshots_and_upgrades_on_mixed_edits() {
    let mut s = scene_with_three();
    let orig_pos = s.element_by_id(1).unwrap().data().world_point;
    s.clear_pending();

    // Pure move across multiple chunk boundaries uses BoxPos (zero element clone).
    s.translate_element(1, 500.0, 250.0);
    s.translate_element(1, 2000.0, -1800.0);
    let cs = s.seal_pending().expect("move should seal");
    assert_eq!(cs.elements.len(), 1);
    assert!(matches!(
        (&cs.elements[0].before, &cs.elements[0].after),
        (
            ElementSnapshot::BoxPos { .. },
            ElementSnapshot::BoxPos { .. }
        )
    ));

    // Undo and redo are bit-exact across chunk boundaries.
    let moved_pos = s.element_by_id(1).unwrap().data().world_point;
    s.apply_change_set(&cs, false);
    assert_eq!(s.element_by_id(1).unwrap().data().world_point, orig_pos);
    s.apply_change_set(&cs, true);
    assert_eq!(s.element_by_id(1).unwrap().data().world_point, moved_pos);

    // Move followed by a width mutation in the same transaction upgrades BoxPos to Present.
    s.translate_element(1, 30.0, 40.0);
    if let Some(mut el) = s.element_by_id_mut(1) {
        el.data_mut().width = 999.0;
    }
    let mixed = s.seal_pending().expect("mixed edit should seal");
    assert!(matches!(
        &mixed.elements[0].before,
        ElementSnapshot::Present {
            element: Some(_),
            ..
        }
    ));
    s.apply_change_set(&mixed, false);
    assert_eq!(s.element_by_id(1).unwrap().data().world_point, moved_pos);
    assert_ne!(s.element_by_id(1).unwrap().data().width, 999.0);
}
