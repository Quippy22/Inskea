use super::*;
use crate::model::HitTest;

pub(super) const CHUNK_SIZE: f64 = 1024.0;

#[derive(Clone, Debug)]
pub(super) struct SceneChunk {
    pub(super) bounds: Rect,
    pub(super) max_order: u64,
    /// Hot spatial metadata (`id`, `order`, `revision`, `bounds`) kept contiguous
    /// in a Structure-of-Arrays layout so culling and hit tests skip cold payloads.
    pub(super) meta: Vec<VisibleKey>,
    pub(super) elements: Vec<Element>,
}

impl SceneChunk {
    pub(super) fn new(bounds: Rect, order: u64) -> Self {
        Self {
            bounds,
            max_order: order,
            meta: Vec::new(),
            elements: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, meta: VisibleKey, element: Element) -> usize {
        if !self.meta.is_empty() {
            self.bounds = self.bounds.union(&meta.bounds);
            self.max_order = self.max_order.max(meta.order);
        } else {
            self.bounds = meta.bounds;
            self.max_order = meta.order;
        }
        let idx = self.meta.len();
        self.meta.push(meta);
        self.elements.push(element);
        idx
    }

    pub(super) fn swap_remove(&mut self, index: usize) -> (VisibleKey, Element, Option<ElementId>) {
        let meta = self.meta.swap_remove(index);
        let element = self.elements.swap_remove(index);
        let moved_id = self.meta.get(index).map(|m| m.id);
        if !self.meta.is_empty() {
            if touches_chunk_edge(self.bounds, meta.bounds) {
                self.recompute_bounds();
            }
            if meta.order == self.max_order {
                self.recompute_max_order();
            }
        }
        (meta, element, moved_id)
    }

    pub(super) fn set_order(&mut self, idx: usize, order: u64) -> bool {
        let Some(meta) = self.meta.get_mut(idx) else {
            return false;
        };
        let old = meta.order;
        meta.order = order;
        if order >= self.max_order {
            self.max_order = order;
        } else if old == self.max_order {
            self.recompute_max_order();
        }
        true
    }

    pub(super) fn update_after_translate(
        &mut self,
        idx: usize,
        old_bounds: Rect,
        dx: f64,
        dy: f64,
        revision: u64,
    ) {
        let new_bounds = Rect::new(
            old_bounds.x + dx,
            old_bounds.y + dy,
            old_bounds.w,
            old_bounds.h,
        );
        self.meta[idx].bounds = new_bounds;
        self.meta[idx].revision = revision;
        let shrunk = (dx > 0.0 && old_bounds.x <= self.bounds.x)
            || (dx < 0.0 && old_bounds.right() >= self.bounds.right())
            || (dy > 0.0 && old_bounds.y <= self.bounds.y)
            || (dy < 0.0 && old_bounds.bottom() >= self.bounds.bottom());
        if self.meta.len() == 1 {
            self.bounds = new_bounds;
        } else if shrunk {
            self.recompute_bounds();
        } else {
            self.bounds = self.bounds.union(&new_bounds);
        }
    }

    fn recompute_bounds(&mut self) {
        let Some(first) = self.meta.first() else {
            self.bounds = Rect::new(0.0, 0.0, 0.0, 0.0);
            return;
        };
        self.bounds = self.meta[1..]
            .iter()
            .fold(first.bounds, |acc, m| acc.union(&m.bounds));
    }

    fn recompute_max_order(&mut self) {
        self.max_order = self.meta.iter().map(|m| m.order).max().unwrap_or(0);
    }
}

fn touches_chunk_edge(chunk_bounds: Rect, elem_bounds: Rect) -> bool {
    elem_bounds.x <= chunk_bounds.x
        || elem_bounds.y <= chunk_bounds.y
        || elem_bounds.right() >= chunk_bounds.right()
        || elem_bounds.bottom() >= chunk_bounds.bottom()
}

fn chunk_coord(value: f64) -> i32 {
    if value.is_nan() {
        0
    } else if value == f64::INFINITY {
        i32::MAX
    } else if value == f64::NEG_INFINITY {
        i32::MIN
    } else {
        (value / CHUNK_SIZE)
            .floor()
            .clamp(i32::MIN as f64, i32::MAX as f64) as i32
    }
}

pub(super) fn chunk_of(point: Point) -> (i32, i32) {
    (chunk_coord(point.x), chunk_coord(point.y))
}

pub(super) fn chunk_origin((x, y): (i32, i32)) -> Point {
    Point::new(x as f64 * CHUNK_SIZE, y as f64 * CHUNK_SIZE)
}

fn expanded_chunk_range(rect: Rect) -> (i32, i32, i32, i32) {
    (
        chunk_coord(rect.x.min(rect.right())).saturating_sub(1),
        chunk_coord(rect.y.min(rect.bottom())).saturating_sub(1),
        chunk_coord(rect.x.max(rect.right())).saturating_add(1),
        chunk_coord(rect.y.max(rect.bottom())).saturating_add(1),
    )
}

fn chunk_count((x0, y0, x1, y1): (i32, i32, i32, i32)) -> i64 {
    (i64::from(x1) - i64::from(x0) + 1).saturating_mul(i64::from(y1) - i64::from(y0) + 1)
}

pub(super) fn is_oversized(bounds: Rect) -> bool {
    bounds.w.abs() > CHUNK_SIZE || bounds.h.abs() > CHUNK_SIZE
}

#[inline]
pub(super) fn bounds_intersect(a: Rect, b: Rect) -> bool {
    a.x <= b.right() && a.right() >= b.x && a.y <= b.bottom() && a.bottom() >= b.y
}

#[inline]
fn bounds_contains(outer: Rect, inner: Rect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && outer.right() >= inner.right()
        && outer.bottom() >= inner.bottom()
}

pub(super) fn element_bounds(element: &Element) -> Rect {
    let base = crate::model::interaction::visual_envelope(element)
        .padded(element.data().style.stroke_width.max(0.0));
    if matches!(element, Element::Frame(_)) {
        base.padded(24.0)
    } else {
        base
    }
}

#[inline]
fn distance_to_bounds(bounds: Rect, point: Point) -> f64 {
    let dx = (bounds.x - point.x).max(0.0).max(point.x - bounds.right());
    let dy = (bounds.y - point.y).max(0.0).max(point.y - bounds.bottom());
    dx * dx + dy * dy
}

/// One element borrowed from its chunk together with its chunk origin.
pub struct VisibleElement<'a> {
    pub element: &'a Element,
    pub origin: Point,
    pub order: u64,
}

/// Lightweight spatial-query entry stored in `SceneChunk::meta`.
#[derive(Clone, Copy, Debug)]
pub struct VisibleKey {
    pub id: ElementId,
    pub order: u64,
    pub revision: u64,
    pub bounds: Rect,
}

#[derive(Debug)]
pub(super) struct ZKeysCache {
    pub(super) version: u64,
    pub(super) total_bounds: Rect,
    pub(super) keys: Vec<VisibleKey>,
}

impl Scene {
    /// Unified adaptive spatial traversal over all chunks (and oversized entries
    /// outside the chunk window) intersecting `view`, passing `(key, meta, elements,
    /// Some((chunk_bounds, max_order)))` for full chunks and 1-element slices with
    /// `None` for oversized entries.
    fn visit_view<'a, R>(
        &'a self,
        view: Rect,
        mut f: impl FnMut((i32, i32), &'a [VisibleKey], &'a [Element], Option<(Rect, u64)>) -> Option<R>,
    ) -> Option<R> {
        let range @ (x0, y0, x1, y1) = expanded_chunk_range(view);
        if chunk_count(range) >= self.chunks.len() as i64 {
            for (&key, chunk) in &self.chunks {
                if bounds_intersect(chunk.bounds, view) {
                    if let Some(hit) = f(
                        key,
                        &chunk.meta,
                        &chunk.elements,
                        Some((chunk.bounds, chunk.max_order)),
                    ) {
                        return Some(hit);
                    }
                }
            }
            return None;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                if let Some(chunk) = self.chunks.get(&(x, y)) {
                    if bounds_intersect(chunk.bounds, view) {
                        if let Some(hit) = f(
                            (x, y),
                            &chunk.meta,
                            &chunk.elements,
                            Some((chunk.bounds, chunk.max_order)),
                        ) {
                            return Some(hit);
                        }
                    }
                }
            }
        }
        for id in &self.oversized {
            let Some(&(key, idx)) = self.locations.get(id) else {
                continue;
            };
            if (x0..=x1).contains(&key.0) && (y0..=y1).contains(&key.1) {
                continue;
            }
            if let Some(chunk) = self.chunks.get(&key) {
                if idx < chunk.meta.len() {
                    if let Some(hit) = f(
                        key,
                        &chunk.meta[idx..idx + 1],
                        &chunk.elements[idx..idx + 1],
                        None,
                    ) {
                        return Some(hit);
                    }
                }
            }
        }
        None
    }

    pub fn visible_elements(&self, view: Rect) -> Vec<VisibleElement<'_>> {
        let mut visible = Vec::new();
        self.visible_elements_into(view, &mut visible);
        visible
    }

    pub fn visible_elements_into<'a>(&'a self, view: Rect, out: &mut Vec<VisibleElement<'a>>) {
        out.clear();
        let _ = self.visit_view(view, |key, meta, elements, chunk_info| {
            let origin = chunk_origin(key);
            let full = chunk_info.is_some_and(|(bounds, _)| bounds_contains(view, bounds));
            for (m, element) in meta.iter().zip(elements) {
                if full || bounds_intersect(m.bounds, view) {
                    out.push(VisibleElement {
                        element,
                        origin,
                        order: m.order,
                    });
                }
            }
            None::<()>
        });
        out.sort_unstable_by_key(|el| el.order);
    }

    pub fn visible_keys_into(&self, view: Rect, out: &mut Vec<VisibleKey>) {
        out.clear();
        if chunk_count(expanded_chunk_range(view)) >= self.chunks.len() as i64 {
            let mut guard = self
                .z_keys_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if guard
                .as_ref()
                .is_none_or(|c| c.version != self.mutation_version)
            {
                let mut keys = Vec::with_capacity(self.locations.len());
                let mut total_bounds: Option<Rect> = None;
                for chunk in self.chunks.values().filter(|c| !c.meta.is_empty()) {
                    total_bounds = Some(match total_bounds {
                        Some(acc) => acc.union(&chunk.bounds),
                        None => chunk.bounds,
                    });
                    keys.extend_from_slice(&chunk.meta);
                }
                keys.sort_unstable_by_key(|k| k.order);
                *guard = Some(ZKeysCache {
                    version: self.mutation_version,
                    total_bounds: total_bounds.unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0)),
                    keys,
                });
            }
            if let Some(cached) = guard.as_ref() {
                if !cached.keys.is_empty() && bounds_intersect(cached.total_bounds, view) {
                    if bounds_contains(view, cached.total_bounds) {
                        out.extend_from_slice(&cached.keys);
                    } else {
                        out.extend(
                            cached
                                .keys
                                .iter()
                                .copied()
                                .filter(|k| bounds_intersect(k.bounds, view)),
                        );
                    }
                }
            }
            return;
        }

        let _ = self.visit_view(view, |_, meta, _, chunk_info| {
            if chunk_info.is_some_and(|(bounds, _)| bounds_contains(view, bounds)) {
                out.extend_from_slice(meta);
            } else {
                out.extend(
                    meta.iter()
                        .copied()
                        .filter(|m| bounds_intersect(m.bounds, view)),
                );
            }
            None::<()>
        });
        out.sort_unstable_by_key(|entry| entry.order);
    }

    pub fn elements_in_view(&self, view: Rect) -> Vec<Element> {
        self.visible_elements(view)
            .into_iter()
            .map(|v| {
                let mut element = v.element.clone();
                element.translate_storage(v.origin.x, v.origin.y);
                element
            })
            .collect()
    }

    pub(super) fn find_stored_in_view<'a, R>(
        &'a self,
        view: Rect,
        mut f: impl FnMut(&'a VisibleKey, &'a Element, Point) -> Option<R>,
    ) -> Option<R> {
        self.visit_view(view, |key, meta, elements, _| {
            let origin = chunk_origin(key);
            meta.iter()
                .zip(elements)
                .find_map(|(m, el)| f(m, el, origin))
        })
    }

    pub fn for_each_visible_element<'a>(
        &'a self,
        view: Rect,
        mut f: impl FnMut(&'a Element, Point),
    ) {
        let _ = self.find_stored_in_view(view, |meta, element, origin| {
            if bounds_intersect(meta.bounds, view) {
                f(element, origin);
            }
            None::<()>
        });
    }

    pub fn hit_test_topmost(&self, point: Point, margin: f64) -> Option<ElementId> {
        self.hit_test_topmost_filtered(point, margin, false)
    }

    /// Topmost unlocked element under `point`, skipping locked elements.
    pub fn hit_test_topmost_unlocked(&self, point: Point, margin: f64) -> Option<ElementId> {
        self.hit_test_topmost_filtered(point, margin, true)
    }

    fn hit_test_topmost_filtered(
        &self,
        point: Point,
        margin: f64,
        skip_locked: bool,
    ) -> Option<ElementId> {
        let query = Rect::new(
            point.x - margin,
            point.y - margin,
            margin * 2.0,
            margin * 2.0,
        );
        let mut best: Option<(u64, ElementId)> = None;
        let _ = self.visit_view(query, |key, meta, elements, chunk_info| {
            if let (Some((best_order, _)), Some((_, max_order))) = (best, chunk_info) {
                if max_order <= best_order {
                    return None;
                }
            }
            let origin = chunk_origin(key);
            let local = Point::new(point.x - origin.x, point.y - origin.y);
            for (m, el) in meta.iter().zip(elements).rev() {
                if skip_locked && el.data().locked {
                    continue;
                }
                if best.is_none_or(|(o, _)| m.order > o)
                    && bounds_intersect(m.bounds, query)
                    && el.hit_test(local, margin)
                {
                    best = Some((m.order, m.id));
                }
            }
            None::<()>
        });
        best.map(|(_, id)| id)
    }

    pub fn point_inside_any_element(&self, point: Point, margin: f64) -> bool {
        let query = Rect::new(
            point.x - margin,
            point.y - margin,
            margin * 2.0,
            margin * 2.0,
        );
        self.find_stored_in_view(query, |meta, element, origin| {
            (!element.data().locked
                && bounds_intersect(meta.bounds, query)
                && element
                    .bounds()
                    .padded(margin)
                    .contains_point(Point::new(point.x - origin.x, point.y - origin.y)))
            .then_some(())
        })
        .is_some()
    }

    pub fn elements_contained_in(&self, rect: Rect) -> Vec<ElementId> {
        let mut contained = Vec::new();
        let _ = self.find_stored_in_view(rect, |meta, element, origin| {
            if !element.data().locked
                && bounds_intersect(meta.bounds, rect)
                && Rect::new(rect.x - origin.x, rect.y - origin.y, rect.w, rect.h)
                    .contains_rect(&element.bounds())
            {
                contained.push((meta.order, meta.id));
            }
            None::<()>
        });
        contained.sort_unstable_by_key(|(order, _)| *order);
        contained.into_iter().map(|(_, id)| id).collect()
    }

    pub fn content_bounds(&self) -> Option<Rect> {
        let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
        let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (&key, chunk) in &self.chunks {
            let origin = chunk_origin(key);
            for element in &chunk.elements {
                let b = element.bounds();
                min_x = min_x.min(b.x + origin.x);
                min_y = min_y.min(b.y + origin.y);
                max_x = max_x.max(b.x + origin.x + b.w);
                max_y = max_y.max(b.y + origin.y + b.h);
            }
        }
        min_x
            .is_finite()
            .then(|| Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
    }

    pub fn has_elements_in_view(&self, view: Rect) -> bool {
        self.visit_view(view, |_, meta, _, _| {
            meta.iter()
                .any(|m| bounds_intersect(m.bounds, view))
                .then_some(())
        })
        .is_some()
    }

    pub fn nearest_element_center(&self, point: Point) -> Option<Point> {
        let mut nearest: Option<(f64, u64, Point)> = None;
        for chunk in self.chunks.values() {
            if nearest.is_some_and(|(best, _, _)| distance_to_bounds(chunk.bounds, point) > best) {
                continue;
            }
            for meta in &chunk.meta {
                let dist = distance_to_bounds(meta.bounds, point);
                if nearest.is_none_or(|(best, ord, _)| {
                    dist.total_cmp(&best).then(meta.order.cmp(&ord)).is_lt()
                }) {
                    nearest = Some((dist, meta.order, meta.bounds.center()));
                }
            }
        }
        nearest.map(|(_, _, center)| center)
    }
}
