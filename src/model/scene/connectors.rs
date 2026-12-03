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
    pub(super) fn connector_ids_bound_to(&self, shape_id: ElementId) -> Vec<ElementId> {
        self.bindings.get(&shape_id).cloned().unwrap_or_default()
    }

    /// Connectors not in `ids` whose start and end are both bound to elements
    /// in `ids`. Transforming those shapes together as a rigid selection
    /// carries these connectors' interior bends and elbow orientation along.
    pub fn doubly_bound_connectors(&self, ids: &[ElementId]) -> Vec<Element> {
        let mut seen = Vec::new();
        let mut result = Vec::new();
        for &shape_id in ids {
            for cid in self.connector_ids_bound_to(shape_id) {
                if ids.contains(&cid) || seen.contains(&cid) {
                    continue;
                }
                seen.push(cid);
                if let Some(el) = self.element_by_id(cid) {
                    if let Element::Connector(ref c) = el {
                        let both_selected =
                            c.start_binding.is_some_and(|b| ids.contains(&b.element))
                                && c.end_binding.is_some_and(|b| ids.contains(&b.element));
                        if both_selected {
                            result.push(el);
                        }
                    }
                }
            }
        }
        result
    }

    /// Re-pin both endpoints of a connector to the shapes they name, dropping
    /// bindings whose shape or point is gone. `None` when nothing moved.
    ///
    /// Each endpoint resolves against its own binding: a connector between two
    /// shapes must keep one end on each, even when only one of them moved.
    fn repinned(&self, connector: Connector) -> Option<Connector> {
        let mut updated = connector;
        let mut changed = false;

        for start in [true, false] {
            let Some(binding) = updated.binding(start) else {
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
                    let slot = if start {
                        updated.points.first_mut()
                    } else {
                        updated.points.last_mut()
                    };
                    if let Some(slot) = slot {
                        if *slot != point {
                            *slot = point;
                            changed = true;
                        }
                    }
                }
                None => {
                    updated.set_binding(start, None);
                    changed = true;
                }
            }
        }

        changed.then_some(updated)
    }

    /// Move every connector endpoint attached to `shape_id` onto its current
    /// connection point, leaving the endpoint held by another shape alone.
    /// Detaches endpoints whose shape or point no longer exists. Changes go
    /// through the journal so undo sees them.
    pub fn refresh_connectors_for(&mut self, shape_id: ElementId) {
        for id in self.connector_ids_bound_to(shape_id) {
            let Some(Element::Connector(current)) = self.element_by_id(id) else {
                continue;
            };
            let Some(updated) = self.repinned(current) else {
                continue;
            };
            if let Some(mut element) = self.element_by_id_mut(id) {
                *element = Element::Connector(updated);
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
            let Some(Element::Connector(current)) = self.element_by_id(id) else {
                continue;
            };
            let Some(updated) = self.repinned(current) else {
                continue;
            };
            if let Some(order) = self.element_order(id) {
                let _ = self.take_element_raw(id);
                self.put_element_raw(Element::Connector(updated), order);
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
    pub(super) fn detach_connectors_from(&mut self, removed: &[ElementId]) {
        let mut connector_ids = Vec::new();
        for shape_id in removed {
            if let Some(bound) = self.bindings.get(shape_id) {
                for &cid in bound {
                    if !connector_ids.contains(&cid) {
                        connector_ids.push(cid);
                    }
                }
            }
        }

        for id in connector_ids {
            let Some(Element::Connector(mut connector)) = self.element_by_id(id) else {
                continue;
            };
            for start in [true, false] {
                if connector
                    .binding(start)
                    .is_some_and(|binding| removed.contains(&binding.element))
                {
                    connector.set_binding(start, None);
                }
            }
            if let Some(mut element) = self.element_by_id_mut(id) {
                *element = Element::Connector(connector);
            }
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
