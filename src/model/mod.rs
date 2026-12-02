pub mod alignment;
mod color;
pub mod elements;
pub mod interaction;
pub mod point;
pub mod rect;
pub mod resize;
pub mod selection;

pub use alignment::{
    align_selection, can_align_selection, distribute_selection, selection_item_count, Alignment,
    Distribution,
};
pub use color::Color;
pub use elements::*;
pub use point::Point;
pub use rect::Rect;

use crate::catalogue::Snippet;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT_SCENE_RENDER_GENERATION: AtomicU32 = AtomicU32::new(0);

/// A persistent group: a set of element ids that stay selected, move, and act together.
pub type GroupId = u64;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Group {
    /// Stable identity for this group, independent of its member elements.
    #[serde(default)]
    pub id: GroupId,
    /// Member element ids, in the order they were grouped.
    pub members: Vec<ElementId>,
}

fn default_next_group_id() -> GroupId {
    1
}

/// The single source of truth for everything on the canvas.
#[derive(Debug)]
pub struct Scene {
    chunks: HashMap<(i32, i32), SceneChunk>,
    /// Element id -> `(chunk_key, index_in_chunk.elements)` for O(1) lookup.
    locations: HashMap<ElementId, ((i32, i32), usize)>,
    oversized: Vec<ElementId>,
    /// Shape id → connectors bound to it. Kept in sync with the stored element
    /// payloads so refreshing a moved shape touches only its own connectors
    /// instead of scanning every element in the document.
    bindings: HashMap<ElementId, Vec<ElementId>>,
    next_order: u64,
    /// Monotonic counter handed to each stored element so renderers can tell
    /// whether that element's payload changed without cloning or comparing it.
    next_revision: u64,
    /// Distinguishes replacement scenes whose element ids and local revisions
    /// happen to match the previous document.
    render_generation: u32,
    /// Bumped on every structural, geometric, or order mutation so caches can
    /// tell whether the scene changed without walking chunks.
    mutation_version: u64,
    pub(crate) next_id: u64,
    pub(crate) groups: Vec<Group>,
    pub(crate) next_group_id: GroupId,
    /// Snippets saved with this document. Local to the open drawing.
    catalogue: Vec<Snippet>,
    pending: Vec<PendingChange>,
    pending_index: HashMap<ElementId, usize>,
    groups_before: Option<GroupSnapshot>,
    next_id_before: Option<u64>,
}

impl Clone for Scene {
    fn clone(&self) -> Self {
        Self {
            chunks: self.chunks.clone(),
            locations: self.locations.clone(),
            oversized: self.oversized.clone(),
            bindings: self.bindings.clone(),
            next_order: self.next_order,
            next_revision: self.next_revision,
            render_generation: self.render_generation,
            mutation_version: self.mutation_version,
            next_id: self.next_id,
            groups: self.groups.clone(),
            next_group_id: self.next_group_id,
            catalogue: self.catalogue.clone(),
            // A clone is a baseline/snapshot of committed state; unsealed
            // journal entries belong only to the live scene.
            pending: Vec::new(),
            pending_index: HashMap::new(),
            groups_before: None,
            next_id_before: None,
        }
    }
}

#[derive(Clone, Debug)]
struct SceneChunk {
    bounds: Rect,
    elements: Vec<StoredElement>,
}

fn recompute_chunk_bounds(elements: &[StoredElement]) -> Rect {
    let Some(first) = elements.first() else {
        return Rect::new(0.0, 0.0, 0.0, 0.0);
    };
    let mut bounds = first.bounds;
    for stored in &elements[1..] {
        bounds = bounds.union(&stored.bounds);
    }
    bounds
}

fn touches_chunk_edge(chunk_bounds: Rect, elem_bounds: Rect) -> bool {
    elem_bounds.x <= chunk_bounds.x
        || elem_bounds.y <= chunk_bounds.y
        || elem_bounds.right() >= chunk_bounds.right()
        || elem_bounds.bottom() >= chunk_bounds.bottom()
}

const CHUNK_SIZE: f64 = 1024.0;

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

fn chunk_of(point: Point) -> (i32, i32) {
    (chunk_coord(point.x), chunk_coord(point.y))
}

fn chunk_origin((x, y): (i32, i32)) -> Point {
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

fn is_oversized(bounds: Rect) -> bool {
    bounds.w.abs() > CHUNK_SIZE || bounds.h.abs() > CHUNK_SIZE
}

fn chunk_count(x0: i32, y0: i32, x1: i32, y1: i32) -> i64 {
    let width = i64::from(x1) - i64::from(x0) + 1;
    let height = i64::from(y1) - i64::from(y0) + 1;
    width.saturating_mul(height)
}

fn bounds_intersect(a: Rect, b: Rect) -> bool {
    a.x <= b.right() && a.right() >= b.x && a.y <= b.bottom() && a.bottom() >= b.y
}

/// Drop element payloads when only the z-order changed, so reorders keep a
/// compact undo entry.
fn normalize_snapshots(
    before: ElementSnapshot,
    after: ElementSnapshot,
) -> (ElementSnapshot, ElementSnapshot) {
    match (&before, &after) {
        (
            ElementSnapshot::Present {
                element: Some(a),
                order: before_order,
            },
            ElementSnapshot::Present {
                element: Some(b),
                order: after_order,
            },
        ) if a == b => (
            ElementSnapshot::Present {
                element: None,
                order: *before_order,
            },
            ElementSnapshot::Present {
                element: None,
                order: *after_order,
            },
        ),
        (
            ElementSnapshot::Present {
                element: None,
                order: before_order,
            },
            ElementSnapshot::Present {
                element: Some(_),
                order: after_order,
            },
        ) => (
            ElementSnapshot::Present {
                element: None,
                order: *before_order,
            },
            ElementSnapshot::Present {
                element: None,
                order: *after_order,
            },
        ),
        _ => (before, after),
    }
}

fn element_bounds(element: &Element) -> Rect {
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
struct StoredElement {
    order: u64,
    /// World-space interaction bounds, computed when the payload was stored.
    /// Keeping them here means culling, hit-testing helpers, and overlays never
    /// have to re-measure glyphs or re-walk path points for an unchanged element.
    bounds: Rect,
    /// Bumped whenever the payload changes, so renderers can skip unchanged
    /// elements without cloning them for comparison.
    revision: u64,
    element: Element,
}

#[derive(Serialize)]
struct SceneFileRef<'a> {
    elements: Vec<Element>,
    next_id: u64,
    groups: &'a [Group],
    next_group_id: GroupId,
    #[serde(skip_serializing_if = "<[Snippet]>::is_empty")]
    catalogue: &'a [Snippet],
}

#[derive(Deserialize)]
struct SceneFile {
    elements: Vec<Element>,
    next_id: u64,
    #[serde(default)]
    groups: Vec<Group>,
    #[serde(default = "default_next_group_id")]
    next_group_id: GroupId,
    #[serde(default)]
    catalogue: Vec<Snippet>,
}

impl Serialize for Scene {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        SceneFileRef {
            elements: self.elements(),
            next_id: self.next_id,
            groups: &self.groups,
            next_group_id: self.next_group_id,
            catalogue: &self.catalogue,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Scene {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let file = SceneFile::deserialize(deserializer)?;
        Ok(Self::from_file(file))
    }
}

impl PartialEq for Scene {
    fn eq(&self, other: &Self) -> bool {
        if self.next_id != other.next_id
            || self.groups != other.groups
            || self.next_group_id != other.next_group_id
            || self.catalogue != other.catalogue
        {
            return false;
        }

        // Compare z-ordered payloads without cloning when both elements live in
        // the same chunk; fall back to world-space comparison only if a boundary
        // rounding difference placed them in adjacent chunks.
        let ours = self.ordered_stored();
        let theirs = other.ordered_stored();
        ours.len() == theirs.len()
            && ours.iter().zip(theirs.iter()).all(|((lk, l), (rk, r))| {
                if lk == rk {
                    l.element == r.element
                } else {
                    let lo = chunk_origin(*lk);
                    let ro = chunk_origin(*rk);
                    let mut le = l.element.clone();
                    let mut re = r.element.clone();
                    le.translate_storage(lo.x, lo.y);
                    re.translate_storage(ro.x, ro.y);
                    le == re
                }
            })
    }
}

/// Mutable absolute-coordinate view of one chunk-stored element.
pub struct ElementMut<'a> {
    scene: &'a mut Scene,
    id: ElementId,
    order: u64,
    element: Option<Element>,
}

impl Deref for ElementMut<'_> {
    type Target = Element;
    fn deref(&self) -> &Element {
        self.element.as_ref().expect("element guard is live")
    }
}

impl DerefMut for ElementMut<'_> {
    fn deref_mut(&mut self) -> &mut Element {
        self.element.as_mut().expect("element guard is live")
    }
}

impl Drop for ElementMut<'_> {
    fn drop(&mut self) {
        if let Some(mut element) = self.element.take() {
            let updates_connections =
                crate::model::elements::connector::connection_points(&element).is_some();
            element.data_mut().id = self.id;
            self.scene.put_element(element, self.order);
            // A shape that can be attached to may have moved. Keep its bound
            // connectors on their connection points as part of the same
            // journal entry, so undo restores both together.
            if updates_connections {
                self.scene.refresh_connectors_for(self.id);
            }
        }
    }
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

/// Snapshot of one element's contribution to a scene change. `element: None`
/// means the element's geometry did not change and only its z-order matters.
#[derive(Clone, Debug, PartialEq)]
pub enum ElementSnapshot {
    Absent,
    Present {
        element: Option<Box<Element>>,
        order: u64,
    },
}

/// A reversible change to one element.
#[derive(Clone, Debug)]
pub struct ElementChange {
    pub id: ElementId,
    pub before: ElementSnapshot,
    pub after: ElementSnapshot,
}

/// A reversible change to the group table.
#[derive(Clone, Debug)]
pub struct GroupChange {
    pub before: Vec<Group>,
    pub before_next_id: GroupId,
    pub after: Vec<Group>,
    pub after_next_id: GroupId,
}

/// A reversible change to the id allocator.
#[derive(Clone, Debug)]
pub struct NextIdChange {
    pub before: u64,
    pub after: u64,
}

/// One undo/redo entry: only the elements (and group/id state) that actually
/// changed, not a copy of the whole document.
#[derive(Clone, Debug, Default)]
pub struct ChangeSet {
    pub elements: Vec<ElementChange>,
    pub groups: Option<GroupChange>,
    pub next_id: Option<NextIdChange>,
}

impl ChangeSet {
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty() && self.groups.is_none() && self.next_id.is_none()
    }
}

#[derive(Clone, Debug)]
struct PendingChange {
    id: ElementId,
    before: ElementSnapshot,
}

#[derive(Clone, Debug)]
struct GroupSnapshot {
    groups: Vec<Group>,
    next_group_id: GroupId,
}

impl Scene {
    /// Creates an empty scene with no elements (IDs start at 1).
    pub fn new() -> Self {
        Self {
            chunks: HashMap::new(),
            locations: HashMap::new(),
            oversized: Vec::new(),
            bindings: HashMap::new(),
            next_order: 0,
            next_revision: 0,
            render_generation: NEXT_SCENE_RENDER_GENERATION.fetch_add(1, Ordering::Relaxed),
            mutation_version: 0,
            next_id: 1,
            groups: Vec::new(),
            next_group_id: 1,
            catalogue: Vec::new(),
            pending: Vec::new(),
            pending_index: HashMap::new(),
            groups_before: None,
            next_id_before: None,
        }
    }

    fn from_file(file: SceneFile) -> Self {
        let mut scene = Self::new();
        scene.next_id = file.next_id;
        scene.groups = file.groups;
        scene.next_group_id = file.next_group_id;
        scene.catalogue = file.catalogue;
        scene.replace_all(file.elements);
        scene.sync_all_connectors();
        scene
    }

    /// Return elements in canvas z-order with absolute world-space geometry.
    pub fn elements(&self) -> Vec<Element> {
        let mut ordered: Vec<_> = self
            .chunks
            .iter()
            .flat_map(|(key, chunk)| {
                let origin = chunk_origin(*key);
                chunk.elements.iter().map(move |stored| {
                    let mut element = stored.element.clone();
                    element.translate_storage(origin.x, origin.y);
                    (stored.order, element)
                })
            })
            .collect();
        ordered.sort_by_key(|(order, _)| *order);
        ordered.into_iter().map(|(_, element)| element).collect()
    }

    /// Borrow each element in storage without cloning or sorting.
    #[allow(dead_code)]
    pub fn for_each_element<F>(&self, mut f: F)
    where
        F: FnMut(&Element),
    {
        for chunk in self.chunks.values() {
            for stored in &chunk.elements {
                f(&stored.element);
            }
        }
    }

    /// Return a z-ordered subset without materializing unrelated chunks.
    pub fn elements_for_ids(&self, ids: &[ElementId]) -> Vec<Element> {
        let mut selected: Vec<_> = ids
            .iter()
            .filter_map(|id| {
                let order = self.element_order(*id)?;
                Some((order, self.element_by_id(*id)?))
            })
            .collect();
        selected.sort_by_key(|(order, _)| *order);
        selected.into_iter().map(|(_, element)| element).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.locations.is_empty()
    }

    pub fn contains_element(&self, id: ElementId) -> bool {
        self.locations.contains_key(&id)
    }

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
        out.sort_by_key(|element| element.order);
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
        out.sort_by_key(|entry| entry.order);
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

    /// Number of elements in the scene.
    pub fn element_count(&self) -> usize {
        self.locations.len()
    }

    /// Number of persistent groups in the scene.
    pub fn group_count(&self) -> usize {
        self.groups.len()
    }

    /// Snippets saved with this document.
    pub fn snippets(&self) -> &[Snippet] {
        &self.catalogue
    }

    /// Add a document-local snippet.
    pub fn add_snippet(&mut self, snippet: Snippet) {
        self.catalogue.retain(|existing| existing.id != snippet.id);
        self.catalogue.push(snippet);
    }

    /// Remove a document-local snippet.
    pub fn remove_snippet(&mut self, id: &str) {
        self.catalogue.retain(|snippet| snippet.id != id);
    }

    /// Toggle a document-local snippet's starred flag.
    pub fn toggle_snippet_star(&mut self, id: &str) {
        if let Some(snippet) = self.catalogue.iter_mut().find(|snippet| snippet.id == id) {
            snippet.starred = !snippet.starred;
        }
    }

    /// Visit every stored element whose chunk or oversized entry may intersect
    /// `view`, stopping early if `f` returns `Some(value)`.
    fn find_stored_in_view<'a, R>(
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

        if chunk_count(x0, y0, x1, y1) > 4096 {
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
    /// searching only nearby chunks and testing without cloning.
    pub fn hit_test_topmost(&self, point: Point, margin: f64) -> Option<ElementId> {
        let query = Rect::new(
            point.x - margin,
            point.y - margin,
            margin * 2.0,
            margin * 2.0,
        );
        let mut candidates: Vec<(&StoredElement, Point)> = Vec::new();
        let _ = self.find_stored_in_view(query, |stored, origin| {
            if bounds_intersect(stored.bounds, query) {
                candidates.push((stored, origin));
            }
            None::<()>
        });
        candidates.sort_by_key(|a| std::cmp::Reverse(a.0.order));
        candidates.into_iter().find_map(|(stored, origin)| {
            let local = Point::new(point.x - origin.x, point.y - origin.y);
            stored
                .element
                .hit_test(local, margin)
                .then(|| stored.element.id())
        })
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
        contained.sort_by_key(|(order, _)| *order);
        contained.into_iter().map(|(_, id)| id).collect()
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

    pub fn element_by_id(&self, id: ElementId) -> Option<Element> {
        let &(key, idx) = self.locations.get(&id)?;
        let mut element = self.chunks.get(&key)?.elements.get(idx)?.element.clone();
        let origin = chunk_origin(key);
        element.translate_storage(origin.x, origin.y);
        Some(element)
    }

    /// Borrow one element's stored (chunk-relative) payload and the origin that
    /// places it in world space. Avoids cloning for render paths that only need
    /// to read the element once.
    pub fn with_element<R>(
        &self,
        id: ElementId,
        f: impl FnOnce(&Element, Point) -> R,
    ) -> Option<R> {
        let &(key, idx) = self.locations.get(&id)?;
        let stored = self.chunks.get(&key)?.elements.get(idx)?;
        Some(f(&stored.element, chunk_origin(key)))
    }

    /// A counter that changes whenever `id`'s payload is written. Returns
    /// `None` for an element that is not in the scene.
    #[cfg(test)]
    pub fn element_revision(&self, id: ElementId) -> Option<u64> {
        self.stored_element(id).map(|stored| stored.revision)
    }

    /// Generation for render keys, changed whenever a new scene is created.
    /// Clones retain it because they represent the same scene snapshot.
    pub fn render_generation(&self) -> u32 {
        self.render_generation
    }

    /// Counter incremented on every scene mutation (add, remove, geometry, reorder).
    pub fn mutation_version(&self) -> u64 {
        self.mutation_version
    }

    pub fn element_by_id_mut(&mut self, id: ElementId) -> Option<ElementMut<'_>> {
        let order = self.element_order(id)?;
        let element = self.take_element(id)?;
        Some(ElementMut {
            scene: self,
            id,
            order,
            element: Some(element),
        })
    }

    /// Translate one element in place. A move drag calls this on every pointer
    /// frame, so it skips the take/put round trip — which would translate a
    /// freehand's points twice and re-measure them — and shifts the cached
    /// bounds alongside the payload instead.
    pub fn translate_element(&mut self, id: ElementId, dx: f64, dy: f64) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let Some(&(key, idx)) = self.locations.get(&id) else {
            return;
        };
        let Some(stored) = self.chunks.get(&key).and_then(|c| c.elements.get(idx)) else {
            return;
        };
        // A connector's bound end stays pinned, so its box does not simply
        // translate; and crossing a chunk changes the payload's frame. Both
        // cases go through the regular remove/reinsert path.
        let center = stored.bounds.center();
        let rehome = matches!(stored.element, Element::Connector(_))
            || chunk_of(center) != chunk_of(Point::new(center.x + dx, center.y + dy));
        if rehome {
            let order = stored.order;
            if let Some(mut element) = self.take_element(id) {
                element.offset(dx, dy);
                self.put_element_raw(element, order);
            }
            return;
        }

        self.record_before(id);
        let revision = self.next_revision;
        self.next_revision = self.next_revision.wrapping_add(1);
        self.mutation_version = self.mutation_version.wrapping_add(1);
        if let Some(chunk) = self.chunks.get_mut(&key) {
            if let Some(stored) = chunk.elements.get_mut(idx) {
                let old_bounds = stored.bounds;
                stored.element.offset(dx, dy);
                let new_bounds = Rect::new(
                    old_bounds.x + dx,
                    old_bounds.y + dy,
                    old_bounds.w,
                    old_bounds.h,
                );
                stored.bounds = new_bounds;
                stored.revision = revision;
                if chunk.elements.len() == 1 {
                    chunk.bounds = new_bounds;
                } else if touches_chunk_edge(chunk.bounds, old_bounds) {
                    chunk.bounds = recompute_chunk_bounds(&chunk.elements);
                } else {
                    chunk.bounds = chunk.bounds.union(&new_bounds);
                }
            }
        }
    }

    fn element_order(&self, id: ElementId) -> Option<u64> {
        self.stored_element(id).map(|stored| stored.order)
    }

    fn stored_element(&self, id: ElementId) -> Option<&StoredElement> {
        let &(key, idx) = self.locations.get(&id)?;
        self.chunks.get(&key)?.elements.get(idx)
    }

    /// Element ids in canvas z-order, without cloning element geometry.
    fn ordered(&self) -> Vec<(u64, ElementId)> {
        let mut ordered: Vec<_> = self
            .chunks
            .values()
            .flat_map(|chunk| {
                chunk
                    .elements
                    .iter()
                    .map(|stored| (stored.order, stored.element.id()))
            })
            .collect();
        ordered.sort_by_key(|(order, _)| *order);
        ordered
    }

    /// Stored elements with their chunk keys in canvas z-order, without cloning geometry.
    fn ordered_stored(&self) -> Vec<((i32, i32), &StoredElement)> {
        let mut ordered: Vec<_> = self
            .chunks
            .iter()
            .flat_map(|(&key, chunk)| chunk.elements.iter().map(move |stored| (key, stored)))
            .collect();
        ordered.sort_by_key(|(_, stored)| stored.order);
        ordered
    }

    /// Capture the state of `id` before its first mutation in this
    /// transaction. Repeated mutations keep the original before-state.
    fn record_before(&mut self, id: ElementId) {
        if let Some(&index) = self.pending_index.get(&id) {
            // An order-only record may be followed by a content change later
            // in the same transaction; upgrade it to a full before snapshot.
            let order = match &self.pending[index].before {
                ElementSnapshot::Present {
                    element: None,
                    order,
                } => Some(*order),
                _ => None,
            };
            if let Some(order) = order {
                if let Some(element) = self.element_by_id(id) {
                    self.pending[index].before = ElementSnapshot::Present {
                        element: Some(Box::new(element)),
                        order,
                    };
                }
            }
            return;
        }
        let before = match self.element_by_id(id) {
            Some(element) => ElementSnapshot::Present {
                element: Some(Box::new(element)),
                order: self.element_order(id).unwrap_or(0),
            },
            None => ElementSnapshot::Absent,
        };
        self.pending_index.insert(id, self.pending.len());
        self.pending.push(PendingChange { id, before });
    }

    /// Record an order-only change without cloning the element.
    fn record_order_before(&mut self, id: ElementId) {
        if self.pending_index.contains_key(&id) {
            return;
        }
        let Some(order) = self.element_order(id) else {
            return;
        };
        self.pending_index.insert(id, self.pending.len());
        self.pending.push(PendingChange {
            id,
            before: ElementSnapshot::Present {
                element: None,
                order,
            },
        });
    }

    fn record_groups_before(&mut self) {
        if self.groups_before.is_none() {
            self.groups_before = Some(GroupSnapshot {
                groups: self.groups.clone(),
                next_group_id: self.next_group_id,
            });
        }
    }

    fn record_next_id_before(&mut self) {
        if self.next_id_before.is_none() {
            self.next_id_before = Some(self.next_id);
        }
    }

    fn element_state(&self, id: ElementId) -> ElementSnapshot {
        match self.element_by_id(id) {
            Some(element) => ElementSnapshot::Present {
                element: Some(Box::new(element)),
                order: self.element_order(id).unwrap_or(0),
            },
            None => ElementSnapshot::Absent,
        }
    }

    /// Seal the accumulated journal into one undo entry. Returns `None` when
    /// the transaction had no net effect.
    pub fn seal_pending(&mut self) -> Option<ChangeSet> {
        let pending = std::mem::take(&mut self.pending);
        self.pending_index = HashMap::new();
        let groups_before = self.groups_before.take();
        let next_id_before = self.next_id_before.take();

        let mut elements = Vec::new();
        for change in pending {
            let after = self.element_state(change.id);
            if change.before == after {
                continue;
            }
            let (before, after) = normalize_snapshots(change.before, after);
            if before == after {
                continue;
            }
            elements.push(ElementChange {
                id: change.id,
                before,
                after,
            });
        }

        let groups = groups_before.and_then(|before| {
            if before.groups == self.groups {
                None
            } else {
                Some(GroupChange {
                    before: before.groups,
                    before_next_id: before.next_group_id,
                    after: self.groups.clone(),
                    after_next_id: self.next_group_id,
                })
            }
        });

        // Adding and then removing an element leaves the scene unchanged; do
        // not create an undo entry just to rewind the id allocator.
        let next_id = if elements.is_empty() {
            None
        } else {
            next_id_before.and_then(|before| {
                (before != self.next_id).then_some(NextIdChange {
                    before,
                    after: self.next_id,
                })
            })
        };

        let changes = ChangeSet {
            elements,
            groups,
            next_id,
        };
        if changes.is_empty() {
            None
        } else {
            Some(changes)
        }
    }

    /// Apply a sealed entry forwards (redo) or backwards (undo).
    pub fn apply_change_set(&mut self, changes: &ChangeSet, forward: bool) {
        self.clear_pending();
        if forward {
            for change in &changes.elements {
                self.apply_snapshot(change.id, &change.after);
            }
        } else {
            for change in changes.elements.iter().rev() {
                self.apply_snapshot(change.id, &change.before);
            }
        }
        if let Some(groups) = &changes.groups {
            if forward {
                self.groups = groups.after.clone();
                self.next_group_id = groups.after_next_id;
            } else {
                self.groups = groups.before.clone();
                self.next_group_id = groups.before_next_id;
            }
        }
        if let Some(next_id) = &changes.next_id {
            self.next_id = if forward {
                next_id.after
            } else {
                next_id.before
            };
        }
        self.sync_all_connectors();
    }

    fn apply_snapshot(&mut self, id: ElementId, snapshot: &ElementSnapshot) {
        match snapshot {
            ElementSnapshot::Absent => {
                self.take_element_raw(id);
            }
            ElementSnapshot::Present {
                element: Some(element),
                order,
            } => {
                self.put_element_raw((**element).clone(), *order);
            }
            ElementSnapshot::Present {
                element: None,
                order,
            } => {
                self.set_element_order_raw(id, *order);
            }
        }
    }

    /// True while the live scene has mutations that have not been sealed.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty() || self.groups_before.is_some() || self.next_id_before.is_some()
    }

    pub fn clear_pending(&mut self) {
        self.pending = Vec::new();
        self.pending_index = HashMap::new();
        self.groups_before = None;
        self.next_id_before = None;
    }

    /// Register the endpoints a connector holds, so refreshing the bound shape
    /// can find it without walking the document.
    fn index_bindings(&mut self, element: &Element) {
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

    fn unindex_bindings(&mut self, element: &Element) {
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

    fn take_element_raw(&mut self, id: ElementId) -> Option<Element> {
        let (key, index) = self.locations.remove(&id)?;
        let (stored, empty, moved_id) = {
            let chunk = self.chunks.get_mut(&key)?;
            let stored = chunk.elements.swap_remove(index);
            let moved_id = chunk.elements.get(index).map(|s| s.element.id());
            let empty = chunk.elements.is_empty();
            if !empty && touches_chunk_edge(chunk.bounds, stored.bounds) {
                chunk.bounds = recompute_chunk_bounds(&chunk.elements);
            }
            (stored, empty, moved_id)
        };
        if let Some(moved_id) = moved_id {
            self.locations.insert(moved_id, (key, index));
        }
        if empty {
            self.chunks.remove(&key);
        }
        self.mutation_version = self.mutation_version.wrapping_add(1);
        let oversized = is_oversized(stored.bounds);
        let origin = chunk_origin(key);
        let mut element = stored.element;
        self.unindex_bindings(&element);
        element.translate_storage(origin.x, origin.y);
        if oversized {
            self.oversized.retain(|candidate| *candidate != id);
        }
        Some(element)
    }

    fn take_element(&mut self, id: ElementId) -> Option<Element> {
        self.record_before(id);
        self.take_element_raw(id)
    }

    fn put_element_raw(&mut self, mut element: Element, order: u64) {
        let id = element.id();
        if self.locations.contains_key(&id) {
            let _ = self.take_element_raw(id);
        }
        let bounds = element_bounds(&element);
        let home = chunk_of(bounds.center());
        let origin = chunk_origin(home);
        self.index_bindings(&element);
        element.translate_storage(-origin.x, -origin.y);
        let revision = self.next_revision;
        self.next_revision = self.next_revision.wrapping_add(1);
        self.mutation_version = self.mutation_version.wrapping_add(1);
        let chunk = self.chunks.entry(home).or_insert_with(|| SceneChunk {
            bounds,
            elements: Vec::new(),
        });
        if !chunk.elements.is_empty() {
            chunk.bounds = chunk.bounds.union(&bounds);
        }
        let idx = chunk.elements.len();
        chunk.elements.push(StoredElement {
            order,
            bounds,
            revision,
            element,
        });
        self.locations.insert(id, (home, idx));
        self.next_order = self.next_order.max(order.saturating_add(1));

        if is_oversized(bounds) {
            self.oversized.push(id);
        }
    }

    fn put_element(&mut self, element: Element, order: u64) {
        self.record_before(element.id());
        self.put_element_raw(element, order);
    }

    fn set_element_order_raw(&mut self, id: ElementId, order: u64) {
        let Some(&(key, idx)) = self.locations.get(&id) else {
            return;
        };
        let mut found = false;
        if let Some(stored) = self
            .chunks
            .get_mut(&key)
            .and_then(|c| c.elements.get_mut(idx))
        {
            stored.order = order;
            found = true;
        }
        if found {
            self.next_order = self.next_order.max(order.saturating_add(1));
            self.mutation_version = self.mutation_version.wrapping_add(1);
        }
    }

    fn set_element_order(&mut self, id: ElementId, order: u64) {
        self.record_order_before(id);
        self.set_element_order_raw(id, order);
    }

    fn replace_all(&mut self, elements: Vec<Element>) {
        self.clear_pending();
        self.chunks.clear();
        self.locations.clear();
        self.oversized.clear();
        self.bindings.clear();
        self.next_order = 0;
        self.mutation_version = self.mutation_version.wrapping_add(1);
        for element in elements {
            let order = self.next_order;
            self.put_element_raw(element, order);
        }
    }

    pub fn remove_by_id(&mut self, id: ElementId) {
        self.remove_elements(&[id]);
    }

    /// Remove several elements and normalize groups once after the batch.
    pub fn remove_elements(&mut self, ids: &[ElementId]) {
        if ids.is_empty() {
            return;
        }
        self.record_groups_before();
        for id in ids {
            let _ = self.take_element(*id);
        }
        for group in &mut self.groups {
            group.members.retain(|member| !ids.contains(member));
        }
        self.detach_connectors_from(ids);
        self.normalize_groups();
    }

    /// Assign IDs to legacy or duplicated groups loaded from older files.
    pub fn ensure_group_ids(&mut self) {
        self.record_groups_before();
        let mut next = self.next_group_id.max(1);
        let mut used = Vec::new();
        for group in &mut self.groups {
            if group.id == 0 || used.contains(&group.id) {
                group.id = next;
                next += 1;
            }
            used.push(group.id);
            next = next.max(group.id.saturating_add(1));
        }
        self.next_group_id = next;
    }

    /// Repair group membership after loading or a scene mutation.
    ///
    /// Groups are flat, so the first group in scene order owns a member when
    /// malformed data contains overlaps. Member order follows canvas order
    /// after normalization, making serialized scenes deterministic.
    pub fn normalize_groups(&mut self) {
        self.ensure_group_ids();
        let mut claimed = HashSet::new();
        let mut groups = Vec::with_capacity(self.groups.len());

        for mut group in std::mem::take(&mut self.groups) {
            group
                .members
                .retain(|id| self.locations.contains_key(id) && !claimed.contains(id));
            group
                .members
                .sort_by_key(|id| self.element_order(*id).unwrap_or(u64::MAX));
            group.members.dedup();
            if group.members.len() >= 2 {
                claimed.extend(group.members.iter().copied());
                groups.push(group);
            }
        }

        self.groups = groups;
    }

    /// The group that contains `id`, if any.
    pub fn group_containing(&self, id: ElementId) -> Option<&Group> {
        self.groups.iter().find(|g| g.members.contains(&id))
    }

    /// Expand `ids` to full groups: every id belonging to a group brings all its members.
    pub fn expand_to_groups(&self, ids: &[ElementId]) -> Vec<ElementId> {
        let mut out: Vec<ElementId> = Vec::new();
        for id in ids {
            if let Some(g) = self.group_containing(*id) {
                for m in &g.members {
                    if !out.contains(m) {
                        out.push(*m);
                    }
                }
            } else if !out.contains(id) {
                out.push(*id);
            }
        }
        out
    }

    /// True if the selection is exactly the members of one group.
    pub fn selection_is_group(&self, ids: &[ElementId]) -> bool {
        if ids.is_empty() {
            return false;
        }
        match self.group_containing(ids[0]) {
            Some(g) => ids.len() == g.members.len() && ids.iter().all(|id| g.members.contains(id)),
            None => false,
        }
    }

    /// Group `ids` into one group, dissolving any existing groups that overlap the members.
    pub fn create_group(&mut self, ids: &[ElementId]) {
        self.record_groups_before();
        self.normalize_groups();
        let members = self.expand_to_groups(ids);
        if members.len() < 2 {
            return;
        }
        self.groups
            .retain(|g| !g.members.iter().any(|m| members.contains(m)));
        let id = self.next_group_id;
        self.next_group_id += 1;
        self.groups.push(Group { id, members });
    }

    /// Remove every group containing any of `ids`, returning the affected member ids.
    pub fn remove_groups_containing(&mut self, ids: &[ElementId]) -> Vec<ElementId> {
        self.record_groups_before();
        let mut removed = Vec::new();
        self.groups.retain(|g| {
            let hit = ids.iter().any(|id| g.members.contains(id));
            if hit {
                removed.extend(g.members.iter().copied());
            }
            !hit
        });
        self.normalize_groups();
        removed
    }

    /// Adds an element to the scene, assigning it a unique ID.
    ///
    /// The element's previous ID is overwritten. Newly added [`Frame`] elements
    /// start at the farthest back layer (`LayerOrder::Back`) so they sit behind
    /// any existing canvas content.
    pub fn add_element(&mut self, mut element: Element) {
        self.record_next_id_before();
        let assigned_id = self.next_id;
        element.data_mut().id = assigned_id;
        self.next_id += 1;
        let is_frame = matches!(element, Element::Frame(_));
        if is_frame {
            let next_order = self.next_frame_order();
            let next_num = self.next_frame_number();
            if let Element::Frame(frame) = &mut element {
                if frame.frame_order == 0 {
                    frame.frame_order = next_order;
                }
                if frame.name.trim().is_empty() {
                    frame.name = format!("Frame {next_num}");
                }
            }
        }
        let order = self.next_order;
        self.put_element(element, order);
        if is_frame {
            self.reorder_selection(&[assigned_id], LayerOrder::Back);
        }
    }

    /// Number of [`Frame`] elements currently in the scene.
    pub fn frame_count(&self) -> usize {
        self.chunks
            .values()
            .flat_map(|chunk| chunk.elements.iter())
            .filter(|stored| matches!(stored.element, Element::Frame(_)))
            .count()
    }

    /// Next 1-based `frame_order` index for a newly added frame.
    pub fn next_frame_order(&self) -> u32 {
        self.chunks
            .values()
            .flat_map(|chunk| chunk.elements.iter())
            .filter_map(|stored| match &stored.element {
                Element::Frame(f) => Some(f.frame_order),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    /// Next unused default number `N` for `"Frame N"`.
    pub fn next_frame_number(&self) -> u32 {
        let mut n = (self.frame_count() as u32).saturating_add(1);
        loop {
            let candidate = format!("Frame {n}");
            let taken = self
                .chunks
                .values()
                .flat_map(|chunk| chunk.elements.iter())
                .any(|stored| {
                    matches!(
                        &stored.element,
                        Element::Frame(f) if f.name.eq_ignore_ascii_case(&candidate)
                    )
                });
            if !taken {
                return n;
            }
            n = n.saturating_add(1);
        }
    }

    /// All [`Frame`] elements in the scene sorted by their page order (`frame_order`, then `id`),
    /// with world-space coordinates materialized.
    pub fn frames_ordered(&self) -> Vec<Frame> {
        let mut frames: Vec<Frame> = self
            .chunks
            .iter()
            .flat_map(|(key, chunk)| {
                let origin = chunk_origin(*key);
                chunk.elements.iter().filter_map(move |stored| {
                    let Element::Frame(f) = &stored.element else {
                        return None;
                    };
                    let mut frame = f.clone();
                    frame.offset(origin.x, origin.y);
                    Some(frame)
                })
            })
            .collect();
        frames.sort_by_key(|f| (f.frame_order, f.data.id));
        frames
    }

    /// Rename a frame by ID. Ignores empty names.
    pub fn rename_frame(&mut self, id: ElementId, new_name: impl Into<String>) {
        let trimmed = new_name.into().trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if let Some(mut el) = self.element_by_id_mut(id) {
            if let Element::Frame(frame) = &mut *el {
                frame.name = trimmed;
            }
        }
    }

    /// Move `frame_id` to `new_index` (0-based) in the document's ordered frame list,
    /// renumbering `frame_order` (`1..=N`) across all frames.
    pub fn reorder_frame(&mut self, frame_id: ElementId, new_index: usize) {
        let mut ordered_ids: Vec<ElementId> = self
            .frames_ordered()
            .into_iter()
            .map(|f| f.data.id)
            .collect();
        let Some(cur_index) = ordered_ids.iter().position(|&id| id == frame_id) else {
            return;
        };
        let target = new_index.min(ordered_ids.len().saturating_sub(1));
        if cur_index == target {
            return;
        }
        let id = ordered_ids.remove(cur_index);
        ordered_ids.insert(target, id);
        for (idx, fid) in ordered_ids.into_iter().enumerate() {
            let desired_order = (idx as u32) + 1;
            let needs_update = self
                .with_element(
                    fid,
                    |el, _| matches!(el, Element::Frame(f) if f.frame_order != desired_order),
                )
                .unwrap_or(false);
            if needs_update {
                if let Some(mut el) = self.element_by_id_mut(fid) {
                    if let Element::Frame(f) = &mut *el {
                        f.frame_order = desired_order;
                    }
                }
            }
        }
    }

    /// Move a selection as one z-order block while preserving internal order.
    pub fn reorder_selection(&mut self, ids: &[ElementId], direction: LayerOrder) {
        let selected_ids = self.expand_to_groups(ids);
        if selected_ids.is_empty() {
            return;
        }

        let elements = self.ordered();
        let selected: Vec<_> = elements
            .iter()
            .filter(|(_, id)| selected_ids.contains(id))
            .map(|(_, id)| *id)
            .collect();
        if selected.is_empty() {
            return;
        }

        let first_selected_index = elements
            .iter()
            .position(|(_, id)| selected_ids.contains(id))
            .unwrap_or(0);
        let elements_before = elements[..first_selected_index]
            .iter()
            .filter(|(_, id)| !selected_ids.contains(id))
            .count();
        let mut remaining: Vec<_> = elements
            .iter()
            .filter(|(_, id)| !selected_ids.contains(id))
            .map(|(_, id)| *id)
            .collect();

        let insert_at = match direction {
            LayerOrder::Back => 0,
            LayerOrder::Backward => elements_before.saturating_sub(1),
            LayerOrder::Forward => (elements_before + 1).min(remaining.len()),
            LayerOrder::Front => remaining.len(),
        };
        remaining.splice(insert_at..insert_at, selected);

        // Reuse the existing order values. Only elements whose position in the
        // stack changed get a journal entry, and those entries are order-only.
        let order_values: Vec<_> = elements.iter().map(|(order, _)| *order).collect();
        for (id, order) in remaining.into_iter().zip(order_values) {
            if self.element_order(id) != Some(order) {
                self.set_element_order(id, order);
            }
        }
    }

    /// Connectors attached to `shape_id`, found through the binding index
    /// without cloning their geometry or scanning the document.
    fn connector_ids_bound_to(&self, shape_id: ElementId) -> Vec<ElementId> {
        self.bindings.get(&shape_id).cloned().unwrap_or_default()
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
    fn detach_connectors_from(&mut self, removed: &[ElementId]) {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerOrder {
    Back,
    Backward,
    Forward,
    Front,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::elements::rect::Rectangle;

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
        s.add_element(Element::Connector(connector));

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
        let stored = s.stored_element(id).unwrap();
        let mut bounds = element_bounds(&stored.element);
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
            s.stored_element(1).unwrap().bounds,
            measured_world_bounds(&s, 1)
        );
    }

    #[test]
    fn translating_across_a_chunk_moves_the_element_to_its_new_chunk() {
        let mut s = scene_with_three();
        s.translate_element(1, 5000.0, 3000.0);
        let stored = s.stored_element(1).unwrap();
        assert_eq!(
            s.locations.get(&1).map(|&(key, _)| key),
            Some(chunk_of(stored.bounds.center()))
        );
        assert_eq!(
            s.stored_element(1).unwrap().bounds,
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
        s.add_element(Element::Connector(Connector {
            data: ElementData::new(0),
            points: vec![corner, Point::new(300.0, 0.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Direct,
            start_binding: Some(ConnectionEnd::new(1, 2)),
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
        }));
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
        s.add_element(Element::Connector(Connector {
            data: ElementData::new(0),
            points: vec![a[5], b[3]].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Direct,
            start_binding: Some(ConnectionEnd::new(1, 5)),
            end_binding: Some(ConnectionEnd::new(2, 3)),
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
        }));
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
    fn dropping_on_a_shape_binds_to_its_nearest_connection_point() {
        let mut s = Scene::new();
        let mut rd = ElementData::new(0);
        rd.world_point = Point::new(0.0, 0.0);
        rd.width = 100.0;
        rd.height = 100.0;
        s.add_element(Element::Rectangle(Rectangle { data: rd }));

        // Inside the shape but nowhere near a grid point: the shape under the
        // cursor still provides a target.
        let (point, binding) = s
            .bind_connection(Point::new(15.0, 12.0), 0.5, None)
            .expect("the shape should bind");
        assert_eq!(binding, ConnectionEnd::new(1, 0));
        assert_eq!(point, Point::new(0.0, 0.0));

        assert!(s
            .bind_connection(Point::new(500.0, 500.0), 14.0, None)
            .is_none());
    }

    #[test]
    fn a_point_within_the_snap_radius_wins_over_the_shape_fallback() {
        let mut s = Scene::new();
        let mut rd = ElementData::new(0);
        rd.world_point = Point::new(0.0, 0.0);
        rd.width = 100.0;
        rd.height = 100.0;
        s.add_element(Element::Rectangle(Rectangle { data: rd }));

        let (point, binding) = s
            .bind_connection(Point::new(52.0, 3.0), 14.0, None)
            .expect("nearby point should bind");
        assert_eq!(binding, ConnectionEnd::new(1, 1));
        assert_eq!(point, Point::new(50.0, 0.0));
    }

    #[test]
    fn hovering_a_shape_shows_its_connection_grid() {
        let mut s = Scene::new();
        let mut rd = ElementData::new(0);
        rd.world_point = Point::new(0.0, 0.0);
        rd.width = 100.0;
        rd.height = 100.0;
        s.add_element(Element::Rectangle(Rectangle { data: rd }));

        let (id, points, highlight) = s
            .connection_guide_at(Point::new(15.0, 12.0), 0.5)
            .expect("hovering the shape should show its grid");
        assert_eq!(id, 1);
        assert_eq!(points[0], Point::new(0.0, 0.0));
        assert_eq!(highlight, Some(0));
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
        s.add_element(Element::Connector(Connector {
            data: ElementData::new(0),
            points: vec![anchor, Point::new(-1800.0, -1998.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Direct,
            start_binding: Some(ConnectionEnd::new(1, 5)),
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
        }));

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
        s.add_element(Element::Chart(chart));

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

        s.add_element(Element::Connector(Connector {
            data: ElementData::new(0),
            points: vec![snapped, Point::new(500.0, 50.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Curved,
            start_binding: Some(binding),
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
        }));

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
            s.add_element(Element::Frame(f));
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
        s.add_element(Element::Frame(frame));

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
        s.add_element(Element::Frame(frame));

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
}
