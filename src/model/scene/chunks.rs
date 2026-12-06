use super::*;
use crate::model::HitTest;

#[derive(Clone, Debug)]
pub(super) struct SceneChunk {
    pub(super) bounds: Rect,
    pub(super) elements: Vec<StoredElement>,
}

pub(super) fn recompute_chunk_bounds(elements: &[StoredElement]) -> Rect {
    let Some(first) = elements.first() else {
        return Rect::new(0.0, 0.0, 0.0, 0.0);
    };
    let mut bounds = first.bounds;
    for stored in &elements[1..] {
        bounds = bounds.union(&stored.bounds);
    }
    bounds
}

pub(super) fn touches_chunk_edge(chunk_bounds: Rect, elem_bounds: Rect) -> bool {
    elem_bounds.x <= chunk_bounds.x
        || elem_bounds.y <= chunk_bounds.y
        || elem_bounds.right() >= chunk_bounds.right()
        || elem_bounds.bottom() >= chunk_bounds.bottom()
}

pub(super) const CHUNK_SIZE: f64 = 1024.0;

/// Chunk indices are 32-bit: at 1024 world units per chunk this covers
/// ±2.2e12 units, far beyond any practical canvas.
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

fn chunk_range(rect: Rect) -> (i32, i32, i32, i32) {
    (
        chunk_coord(rect.x.min(rect.right())),
        chunk_coord(rect.y.min(rect.bottom())),
        chunk_coord(rect.x.max(rect.right())),
        chunk_coord(rect.y.max(rect.bottom())),
    )
}

pub(super) fn is_oversized(bounds: Rect) -> bool {
    bounds.w.abs() > CHUNK_SIZE || bounds.h.abs() > CHUNK_SIZE
}

fn chunk_count(x0: i32, y0: i32, x1: i32, y1: i32) -> i64 {
    let width = i64::from(x1) - i64::from(x0) + 1;
    let height = i64::from(y1) - i64::from(y0) + 1;
    width.saturating_mul(height)
}

pub(super) fn bounds_intersect(a: Rect, b: Rect) -> bool {
    a.x <= b.right() && a.right() >= b.x && a.y <= b.bottom() && a.bottom() >= b.y
}

pub(super) fn element_bounds(element: &Element) -> Rect {
    let base = crate::model::interaction::visual_envelope(element)
        .padded(element.data().style.stroke_width.max(0.0));
    // Frame header badges sit up to 24 world units above the frame rect (and
    // rotate with the frame), so include that extent in spatial culling and hit
    // testing while keeping `bounds.center()` unchanged.
    if matches!(element, Element::Frame(_)) {
        base.padded(24.0)
    } else {
        base
    }
}

/// Squared distance from `point` to the nearest point of `bounds`.
fn distance_to_bounds(bounds: Rect, point: Point) -> f64 {
    let dx = (bounds.x - point.x).max(0.0).max(point.x - bounds.right());
    let dy = (bounds.y - point.y).max(0.0).max(point.y - bounds.bottom());
    dx * dx + dy * dy
}

#[derive(Clone, Debug)]
pub(super) struct StoredElement {
    pub(super) order: u64,
    /// World-space interaction bounds, computed when the payload was stored.
    /// Keeping them here means culling, hit-testing helpers, and overlays never
    /// have to re-measure glyphs or re-walk path points for an unchanged element.
    pub(super) bounds: Rect,
    /// Bumped whenever the payload changes, so renderers can skip unchanged
    /// elements without cloning them for comparison.
    pub(super) revision: u64,
    pub(super) element: Element,
}

/// One element borrowed from its chunk, together with the chunk origin needed
/// to place it in world space.
pub struct VisibleElement<'a> {
    pub element: &'a Element,
    pub origin: Point,
    pub order: u64,
}

/// Lightweight spatial-query entry for render caching and LOD filtering without
/// holding borrows into the scene or doing extra revision lookups.
#[derive(Clone, Copy, Debug)]
pub struct VisibleKey {
    pub id: ElementId,
    pub order: u64,
    pub revision: u64,
    pub bounds: Rect,
}

impl Scene {
    /// Borrow just the elements intersecting the view from their spatial
    /// chunks; element geometry stays relative to each chunk origin, so the
    /// canvas can render it under a per-chunk translation without cloning.
    pub fn visible_elements(&self, view: Rect) -> Vec<VisibleElement<'_>> {
        let mut visible = Vec::new();
        self.visible_elements_into(view, &mut visible);
        visible
    }

    /// Populate `out` with z-ordered elements intersecting `view`, reusing its
    /// allocation across pan/zoom frames without intermediate `HashSet`s.
    pub fn visible_elements_into<'a>(&'a self, view: Rect, out: &mut Vec<VisibleElement<'a>>) {
        out.clear();
        let _ = self.find_stored_in_view(view, |stored, origin| {
            if bounds_intersect(stored.bounds, view) {
                out.push(VisibleElement {
                    element: &stored.element,
                    origin,
                    order: stored.order,
                });
            }
            None::<()>
        });
        out.sort_unstable_by_key(|element| element.order);
    }

    /// Populate `out` with z-ordered `VisibleKey`s intersecting `view`, reusing
    /// `out`'s allocation across pan/zoom frames.
    pub fn visible_keys_into(&self, view: Rect, out: &mut Vec<VisibleKey>) {
        out.clear();
        let _ = self.find_stored_in_view(view, |stored, _| {
            if bounds_intersect(stored.bounds, view) {
                out.push(VisibleKey {
                    id: stored.element.id(),
                    order: stored.order,
                    revision: stored.revision,
                    bounds: stored.bounds,
                });
            }
            None::<()>
        });
        out.sort_unstable_by_key(|entry| entry.order);
    }

    /// Materialize just the elements intersecting the view.
    pub fn elements_in_view(&self, view: Rect) -> Vec<Element> {
        self.visible_elements(view)
            .into_iter()
            .map(|visible| {
                let mut element = visible.element.clone();
                element.translate_storage(visible.origin.x, visible.origin.y);
                element
            })
            .collect()
    }

    /// Visit every stored element whose chunk or oversized entry may intersect
    /// `view`, stopping early if `f` returns `Some(value)`.
    pub(super) fn find_stored_in_view<'a, R>(
        &'a self,
        view: Rect,
        mut f: impl FnMut(&'a StoredElement, Point) -> Option<R>,
    ) -> Option<R> {
        let (x0, y0, x1, y1) = chunk_range(view);
        let (x0, y0, x1, y1) = (
            x0.saturating_sub(1),
            y0.saturating_sub(1),
            x1.saturating_add(1),
            y1.saturating_add(1),
        );

        if chunk_count(x0, y0, x1, y1) >= self.chunks.len() as i64 {
            for (&key, chunk) in &self.chunks {
                if !bounds_intersect(chunk.bounds, view) {
                    continue;
                }
                let origin = chunk_origin(key);
                for stored in &chunk.elements {
                    if let Some(hit) = f(stored, origin) {
                        return Some(hit);
                    }
                }
            }
            return None;
        }

        for x in x0..=x1 {
            for y in y0..=y1 {
                let key = (x, y);
                let Some(chunk) = self.chunks.get(&key) else {
                    continue;
                };
                if !bounds_intersect(chunk.bounds, view) {
                    continue;
                }
                let origin = chunk_origin(key);
                for stored in &chunk.elements {
                    if let Some(hit) = f(stored, origin) {
                        return Some(hit);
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
            if let Some(stored) = self.chunks.get(&key).and_then(|c| c.elements.get(idx)) {
                if let Some(hit) = f(stored, chunk_origin(key)) {
                    return Some(hit);
                }
            }
        }

        None
    }

    /// Borrow each element whose bounds intersect `view` together with its chunk
    /// origin, without cloning or sorting.
    pub fn for_each_visible_element<'a>(
        &'a self,
        view: Rect,
        mut f: impl FnMut(&'a Element, Point),
    ) {
        let _ = self.find_stored_in_view(view, |stored, origin| {
            if bounds_intersect(stored.bounds, view) {
                f(&stored.element, origin);
            }
            None::<()>
        });
    }

    /// Return the frontmost element hit by `point` within `margin` world units,
    /// searching only nearby chunks and testing without cloning or heap allocation.
    pub fn hit_test_topmost(&self, point: Point, margin: f64) -> Option<ElementId> {
        let query = Rect::new(
            point.x - margin,
            point.y - margin,
            margin * 2.0,
            margin * 2.0,
        );
        let mut best: Option<(u64, ElementId)> = None;
        let _ = self.find_stored_in_view(query, |stored, origin| {
            if best.is_some_and(|(best_order, _)| stored.order <= best_order) {
                return None;
            }
            if bounds_intersect(stored.bounds, query) {
                let local = Point::new(point.x - origin.x, point.y - origin.y);
                if stored.element.hit_test(local, margin) {
                    best = Some((stored.order, stored.element.id()));
                }
            }
            None::<()>
        });
        best.map(|(_, id)| id)
    }

    /// True if `point` lies inside any element's padded bounds, searching only
    /// nearby chunks without cloning.
    pub fn point_inside_any_element(&self, point: Point, margin: f64) -> bool {
        let query = Rect::new(
            point.x - margin,
            point.y - margin,
            margin * 2.0,
            margin * 2.0,
        );
        self.find_stored_in_view(query, |stored, origin| {
            if !bounds_intersect(stored.bounds, query) {
                return None;
            }
            let local = Point::new(point.x - origin.x, point.y - origin.y);
            stored
                .element
                .bounds()
                .padded(margin)
                .contains_point(local)
                .then_some(())
        })
        .is_some()
    }

    /// Return z-ordered IDs of elements whose layout bounds are fully contained
    /// inside `rect`, querying only overlapping chunks without cloning.
    pub fn elements_contained_in(&self, rect: Rect) -> Vec<ElementId> {
        let mut contained: Vec<(u64, ElementId)> = Vec::new();
        let _ = self.find_stored_in_view(rect, |stored, origin| {
            if bounds_intersect(stored.bounds, rect) {
                let local_rect = Rect::new(rect.x - origin.x, rect.y - origin.y, rect.w, rect.h);
                if local_rect.contains_rect(&stored.element.bounds()) {
                    contained.push((stored.order, stored.element.id()));
                }
            }
            None::<()>
        });
        contained.sort_unstable_by_key(|(order, _)| *order);
        contained.into_iter().map(|(_, id)| id).collect()
    }

    /// World-space union of every element's layout bounds without cloning or sorting.
    pub fn content_bounds(&self) -> Option<Rect> {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for (&key, chunk) in &self.chunks {
            let origin = chunk_origin(key);
            for stored in &chunk.elements {
                let b = stored.element.bounds();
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

    /// True when at least one element intersects the view. Stops at the first
    /// hit instead of collecting the visible set.
    pub fn has_elements_in_view(&self, view: Rect) -> bool {
        self.find_stored_in_view(view, |stored, _| {
            bounds_intersect(stored.bounds, view).then_some(())
        })
        .is_some()
    }

    /// Center of the element whose visual bounds are nearest to `point`.
    pub fn nearest_element_center(&self, point: Point) -> Option<Point> {
        let mut nearest: Option<(f64, u64, Point)> = None;
        for chunk in self.chunks.values() {
            if let Some((best, _, _)) = nearest {
                if distance_to_bounds(chunk.bounds, point) > best {
                    continue;
                }
            }
            for stored in &chunk.elements {
                let distance = distance_to_bounds(stored.bounds, point);
                let closer = nearest.is_none_or(|(best, best_order, _)| {
                    distance
                        .total_cmp(&best)
                        .then(stored.order.cmp(&best_order))
                        .is_lt()
                });
                if closer {
                    nearest = Some((distance, stored.order, stored.bounds.center()));
                }
            }
        }
        nearest.map(|(_, _, center)| center)
    }
}
