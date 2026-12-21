use super::*;

impl Scene {
    /// Register the endpoints a connector holds, so refreshing the bound shape
    /// can find it without walking the document.
    pub(super) fn index_bindings(&mut self, element: &Element) {
        let Element::Connector(connector) = element else {
            return;
        };
        for binding in [connector.start_binding, connector.end_binding]
            .into_iter()
            .flatten()
        {
            let connectors = self.bindings.entry(binding.element).or_default();
            if !connectors.contains(&connector.data.id) {
                connectors.push(connector.data.id);
            }
        }
    }

    pub(super) fn unindex_bindings(&mut self, element: &Element) {
        let Element::Connector(connector) = element else {
            return;
        };
        for binding in [connector.start_binding, connector.end_binding]
            .into_iter()
            .flatten()
        {
            if let Some(connectors) = self.bindings.get_mut(&binding.element) {
                connectors.retain(|id| *id != connector.data.id);
                if connectors.is_empty() {
                    self.bindings.remove(&binding.element);
                }
            }
        }
    }

    /// Connectors attached to `shape_id`, found through the binding index
    /// without cloning their geometry or scanning the document.
    #[cfg(test)]
    pub(super) fn connector_ids_bound_to(&self, shape_id: ElementId) -> Vec<ElementId> {
        self.bindings.get(&shape_id).cloned().unwrap_or_default()
    }

    /// Connectors not in `ids` whose start and end are both bound to elements
    /// in `ids`. Transforming those shapes together as a rigid selection
    /// carries these connectors' interior bends and elbow orientation along.
    pub fn doubly_bound_connectors(&self, ids: &[ElementId]) -> Vec<Element> {
        if ids.is_empty() {
            return Vec::new();
        }
        let id_set: FastHashSet<ElementId> = ids.iter().copied().collect();
        let mut seen = FastHashSet::default();
        let mut result = Vec::new();
        for &shape_id in ids {
            let Some(bound) = self.bindings.get(&shape_id) else {
                continue;
            };
            for &cid in bound {
                if id_set.contains(&cid) || !seen.insert(cid) {
                    continue;
                }
                if let Some(Some(el)) = self.with_element(cid, |el, origin| {
                    let Element::Connector(c) = el else {
                        return None;
                    };
                    let both_selected =
                        c.start_binding.is_some_and(|b| id_set.contains(&b.element))
                            && c.end_binding.is_some_and(|b| id_set.contains(&b.element));
                    both_selected.then(|| {
                        let mut cloned = el.clone();
                        cloned.translate_storage(origin.x, origin.y);
                        cloned
                    })
                }) {
                    result.push(el);
                }
            }
        }
        result
    }

    /// Inspect a connector without cloning to determine whether either bound
    /// endpoint moved or lost its target shape. Returns `None` when nothing
    /// changed so callers skip cloning and mutating untouched connectors.
    fn compute_repin(&self, id: ElementId) -> Option<RepinUpdate> {
        let (start_binding, end_binding, first_world, last_world) =
            self.with_element(id, |el, origin| {
                let Element::Connector(connector) = el else {
                    return None;
                };
                let first = connector
                    .points
                    .first()
                    .map(|p| Point::new(p.x + origin.x, p.y + origin.y));
                let last = connector
                    .points
                    .last()
                    .map(|p| Point::new(p.x + origin.x, p.y + origin.y));
                Some((connector.start_binding, connector.end_binding, first, last))
            })??;

        if start_binding.is_none() && end_binding.is_none() {
            return None;
        }

        let mut update = RepinUpdate::default();
        let mut changed = false;

        for (start, binding, current_pt) in [
            (true, start_binding, first_world),
            (false, end_binding, last_world),
        ] {
            let Some(binding) = binding else {
                continue;
            };
            let point = self
                .with_element(binding.element, |element, origin| {
                    connector::binding_point(element, binding)
                        .map(|p| Point::new(p.x + origin.x, p.y + origin.y))
                })
                .flatten();
            match point {
                Some(point) => {
                    if let Some(current) = current_pt {
                        if current != point {
                            if start {
                                update.start_point = Some(point);
                            } else {
                                update.end_point = Some(point);
                            }
                            changed = true;
                        }
                    }
                }
                None => {
                    if start {
                        update.clear_start_binding = true;
                    } else {
                        update.clear_end_binding = true;
                    }
                    changed = true;
                }
            }
        }

        changed.then_some(update)
    }

    /// Move every connector endpoint attached to `shape_id` onto its current
    /// connection point, leaving the endpoint held by another shape alone.
    /// Detaches endpoints whose shape or point no longer exists. Changes go
    /// through the journal so undo sees them.
    pub fn refresh_connectors_for(&mut self, shape_id: ElementId) {
        let Some(ids) = self.bindings.get(&shape_id).cloned() else {
            return;
        };
        for id in ids {
            let Some(update) = self.compute_repin(id) else {
                continue;
            };
            if let Some(mut element) = self.element_by_id_mut(id) {
                if let Element::Connector(connector) = &mut *element {
                    update.apply(connector);
                }
            }
        }
    }

    /// Resolve every connector binding without journaling. Used after undo,
    /// redo, and loading, where snapshots already carry the intended geometry.
    pub fn sync_all_connectors(&mut self) {
        if self.connector_ids.is_empty() {
            return;
        }
        let mut connector_ids: Vec<(u64, ElementId)> = self
            .connector_ids
            .iter()
            .filter_map(|&id| self.element_order(id).map(|order| (order, id)))
            .collect();
        connector_ids.sort_unstable_by_key(|(order, _)| *order);

        for (_, id) in connector_ids {
            let Some(update) = self.compute_repin(id) else {
                continue;
            };
            if let Some(order) = self.element_order(id) {
                if let Some(mut element) = self.take_element_raw(id) {
                    if let Element::Connector(connector) = &mut element {
                        update.apply(connector);
                    }
                    self.put_element_raw(element, order);
                }
            }
        }
    }

    /// The nearest connection point to `point`, if one lies within
    /// `threshold` world units. Only nearby chunks are searched without cloning.
    ///
    /// Interior center anchors (`index == 4`) are skipped for images, frames,
    /// and large shapes so drawing lines/arrows across their interior never
    /// snaps unexpectedly to the middle.
    pub fn snap_connection(
        &self,
        point: Point,
        threshold: f64,
        exclude: Option<ElementId>,
    ) -> Option<(Point, connector::ConnectionEnd)> {
        let view = Rect::new(
            point.x - threshold,
            point.y - threshold,
            threshold * 2.0,
            threshold * 2.0,
        );
        let mut best: Option<(f64, u64, Point, ConnectionEnd)> = None;
        let _ = self.find_stored_in_view(view, |meta, element, origin| {
            let id = meta.id;
            if exclude == Some(id) || !bounds_intersect(meta.bounds, view) {
                return None;
            }
            let local_pts = connector::all_connection_points(element)?;
            for (index, pt) in local_pts.into_iter().enumerate() {
                if is_interior_center_suppressed(element, index, threshold) {
                    continue;
                }
                let world = Point::new(pt.x + origin.x, pt.y + origin.y);
                let dist = (world.x - point.x).hypot(world.y - point.y);
                if dist <= threshold
                    && best.is_none_or(|(best_d, best_ord, _, _)| {
                        dist < best_d || (dist == best_d && meta.order > best_ord)
                    })
                {
                    best = Some((dist, meta.order, world, ConnectionEnd::new(id, index)));
                }
            }
            None::<()>
        });
        best.map(|(_, _, pt, end)| (pt, end))
    }

    /// Bind an endpoint to a shape connection point only when the pointer is
    /// actually within `threshold` world units of that connection point.
    ///
    /// Keeping binding strict to the snap radius allows drawing lines, arrows,
    /// and annotations freely inside rectangles, frames, and on top of images
    /// while still attaching cleanly when aiming near a perimeter handle.
    pub fn bind_connection(
        &self,
        point: Point,
        threshold: f64,
        exclude: Option<ElementId>,
    ) -> Option<(Point, ConnectionEnd)> {
        self.snap_connection(point, threshold, exclude)
    }

    /// The connection grid of the shape near `point`, for the hover overlay.
    ///
    /// Hollow dots appear when approaching a shape's connection points (within
    /// `2.5 * threshold`), and a dot highlights solid only when within
    /// `threshold` so the guide matches actual snap behaviour.
    pub fn connection_guide_at(
        &self,
        point: Point,
        threshold: f64,
    ) -> Option<(ElementId, Vec<Point>, Option<usize>)> {
        let preview_radius = threshold * 2.5;
        let view = Rect::new(
            point.x - preview_radius,
            point.y - preview_radius,
            preview_radius * 2.0,
            preview_radius * 2.0,
        );
        struct GuideCandidate {
            dist: f64,
            order: u64,
            id: ElementId,
            points: Vec<Point>,
            highlight: Option<usize>,
        }
        let mut best: Option<GuideCandidate> = None;
        let _ = self.find_stored_in_view(view, |meta, element, origin| {
            if !bounds_intersect(meta.bounds, view) {
                return None;
            }
            let local_pts = connector::all_connection_points(element)?;
            let mut world_pts = Vec::with_capacity(local_pts.len());
            let mut closest_dist = preview_radius;
            let mut closest_visible_idx = None;
            for (index, pt) in local_pts.into_iter().enumerate() {
                if is_interior_center_suppressed(element, index, threshold) {
                    continue;
                }
                let world = Point::new(pt.x + origin.x, pt.y + origin.y);
                let dist = (world.x - point.x).hypot(world.y - point.y);
                let visible_idx = world_pts.len();
                world_pts.push(world);
                if dist <= closest_dist {
                    closest_dist = dist;
                    closest_visible_idx = Some(visible_idx);
                }
            }
            if let Some(visible_idx) = closest_visible_idx {
                let highlight = (closest_dist <= threshold).then_some(visible_idx);
                if best.as_ref().is_none_or(|b| {
                    closest_dist < b.dist || (closest_dist == b.dist && meta.order > b.order)
                }) {
                    best = Some(GuideCandidate {
                        dist: closest_dist,
                        order: meta.order,
                        id: meta.id,
                        points: world_pts,
                        highlight,
                    });
                }
            }
            None::<()>
        });
        best.map(|b| (b.id, b.points, b.highlight))
    }

    /// Drop bindings that point at elements that are about to disappear, using
    /// the O(1) `bindings` index instead of scanning every element in the scene.
    pub(super) fn detach_connectors_from(
        &mut self,
        removed: &[ElementId],
        removed_set: &FastHashSet<ElementId>,
    ) {
        if self.bindings.is_empty() {
            return;
        }
        let mut seen = FastHashSet::default();
        let mut connector_ids = Vec::new();
        for shape_id in removed {
            if let Some(bound) = self.bindings.get(shape_id) {
                for &cid in bound {
                    if seen.insert(cid) {
                        connector_ids.push(cid);
                    }
                }
            }
        }

        for id in connector_ids {
            let Some(mut element) = self.element_by_id_mut(id) else {
                continue;
            };
            if let Element::Connector(connector) = &mut *element {
                for start in [true, false] {
                    if connector
                        .binding(start)
                        .is_some_and(|binding| removed_set.contains(&binding.element))
                    {
                        connector.set_binding(start, None);
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct RepinUpdate {
    start_point: Option<Point>,
    clear_start_binding: bool,
    end_point: Option<Point>,
    clear_end_binding: bool,
}

impl RepinUpdate {
    fn apply(self, connector: &mut Connector) {
        if let Some(point) = self.start_point {
            if let Some(slot) = connector.points.first_mut() {
                *slot = point;
            }
        }
        if self.clear_start_binding {
            connector.set_binding(true, None);
        }
        if let Some(point) = self.end_point {
            if let Some(slot) = connector.points.last_mut() {
                *slot = point;
            }
        }
        if self.clear_end_binding {
            connector.set_binding(false, None);
        }
    }
}

/// Suppress the interior center connection point (`index == 4`) on images,
/// frames, and large shapes so freehand annotations, lines, and arrows drawn
/// across their interior are never unexpectedly pulled to the middle.
fn is_interior_center_suppressed(element: &Element, index: usize, threshold: f64) -> bool {
    if index != 4 {
        return false;
    }
    match element {
        Element::Image(_) | Element::Frame(_) => true,
        _ => {
            let bounds = element.bounds();
            bounds.w.min(bounds.h) > threshold * 6.0
        }
    }
}
