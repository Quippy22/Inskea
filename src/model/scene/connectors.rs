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
        let id_set: HashSet<ElementId> = ids.iter().copied().collect();
        let mut seen = HashSet::new();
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
        let mut connector_ids: Vec<(u64, ElementId)> = self
            .chunks
            .values()
            .flat_map(|chunk| {
                chunk.elements.iter().filter_map(|stored| {
                    matches!(stored.element, Element::Connector(_))
                        .then_some((stored.order, stored.element.id()))
                })
            })
            .collect();
        connector_ids.sort_by_key(|(order, _)| *order);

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
        let _ = self.find_stored_in_view(view, |stored, origin| {
            let id = stored.element.id();
            if exclude == Some(id) || !bounds_intersect(stored.bounds, view) {
                return None;
            }
            let local_pts = connector::all_connection_points(&stored.element)?;
            for (index, pt) in local_pts.into_iter().enumerate() {
                let world = Point::new(pt.x + origin.x, pt.y + origin.y);
                let dist = (world.x - point.x).hypot(world.y - point.y);
                if dist <= threshold
                    && best.is_none_or(|(best_d, best_ord, _, _)| {
                        dist < best_d || (dist == best_d && stored.order > best_ord)
                    })
                {
                    best = Some((dist, stored.order, world, ConnectionEnd::new(id, index)));
                }
            }
            None::<()>
        });
        best.map(|(_, _, pt, end)| (pt, end))
    }

    /// Bind an endpoint to the nearest connection point. The tight snap radius
    /// wins first; if no point is that close, the shape under the cursor
    /// provides its nearest point so dropping an arrow anywhere on a shape
    /// attaches instead of requiring pixel-perfect aim.
    pub fn bind_connection(
        &self,
        point: Point,
        threshold: f64,
        exclude: Option<ElementId>,
    ) -> Option<(Point, ConnectionEnd)> {
        if let Some(snap) = self.snap_connection(point, threshold, exclude) {
            return Some(snap);
        }
        let (shape_id, points) = self.connection_shape_points_at(point, exclude)?;
        let (index, target) = nearest_connection(&points, point)?;
        Some((target, ConnectionEnd::new(shape_id, index)))
    }

    /// The topmost shape (an element with connection points) under `point`,
    /// returning its id and world-space connection points without cloning the element.
    fn connection_shape_points_at(
        &self,
        point: Point,
        exclude: Option<ElementId>,
    ) -> Option<(ElementId, Vec<Point>)> {
        let margin = interaction::HIT_MARGIN;
        let view = Rect::new(
            point.x - margin,
            point.y - margin,
            margin * 2.0,
            margin * 2.0,
        );
        let mut best: Option<(u64, &StoredElement, Point)> = None;
        let _ = self.find_stored_in_view(view, |stored, origin| {
            let id = stored.element.id();
            if exclude == Some(id)
                || !bounds_intersect(stored.bounds, view)
                || connector::connection_points(&stored.element).is_none()
            {
                return None;
            }
            let local = Point::new(point.x - origin.x, point.y - origin.y);
            if stored.element.bounds().padded(margin).contains_point(local)
                && best.is_none_or(|(best_ord, _, _)| stored.order > best_ord)
            {
                best = Some((stored.order, stored, origin));
            }
            None::<()>
        });
        let (_, stored, origin) = best?;
        let points = connector::all_connection_points(&stored.element)?
            .into_iter()
            .map(|p| Point::new(p.x + origin.x, p.y + origin.y))
            .collect();
        Some((stored.element.id(), points))
    }

    /// The connection grid of the shape nearest to `point`, for the hover
    /// overlay. Shows whenever the cursor is over a shape, and highlights the
    /// point a release would bind to.
    pub fn connection_guide_at(
        &self,
        point: Point,
        threshold: f64,
    ) -> Option<(ElementId, Vec<Point>, Option<usize>)> {
        let view = Rect::new(
            point.x - threshold,
            point.y - threshold,
            threshold * 2.0,
            threshold * 2.0,
        );
        let mut best: Option<(f64, u64, ElementId, Vec<Point>, usize)> = None;
        let _ = self.find_stored_in_view(view, |stored, origin| {
            if !bounds_intersect(stored.bounds, view) {
                return None;
            }
            let local_pts = connector::all_connection_points(&stored.element)?;
            let mut closest_idx = None;
            let mut closest_dist = threshold;
            for (index, pt) in local_pts.iter().enumerate() {
                let dist = (pt.x + origin.x - point.x).hypot(pt.y + origin.y - point.y);
                if dist <= closest_dist {
                    closest_dist = dist;
                    closest_idx = Some(index);
                }
            }
            if let Some(index) = closest_idx {
                if best.as_ref().is_none_or(|(best_d, best_ord, _, _, _)| {
                    closest_dist < *best_d || (closest_dist == *best_d && stored.order > *best_ord)
                }) {
                    let world_pts = local_pts
                        .into_iter()
                        .map(|p| Point::new(p.x + origin.x, p.y + origin.y))
                        .collect();
                    best = Some((
                        closest_dist,
                        stored.order,
                        stored.element.id(),
                        world_pts,
                        index,
                    ));
                }
            }
            None::<()>
        });
        if let Some((_, _, id, points, index)) = best {
            return Some((id, points, Some(index)));
        }
        let (shape_id, points) = self.connection_shape_points_at(point, None)?;
        let (index, _) = nearest_connection(&points, point)?;
        Some((shape_id, points, Some(index)))
    }

    /// Drop bindings that point at elements that are about to disappear, using
    /// the O(1) `bindings` index instead of scanning every element in the scene.
    pub(super) fn detach_connectors_from(
        &mut self,
        removed: &[ElementId],
        removed_set: &HashSet<ElementId>,
    ) {
        let mut seen = HashSet::new();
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

/// Index and position of the connection point closest to `point`.
fn nearest_connection(points: &[Point], point: Point) -> Option<(usize, Point)> {
    points
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = (a.x - point.x).hypot(a.y - point.y);
            let db = (b.x - point.x).hypot(b.y - point.y);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(index, candidate)| (index, *candidate))
}
