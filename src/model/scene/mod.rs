mod chunks;
mod connectors;
mod digest;
mod frames;
mod groups;
mod history;
#[cfg(test)]
mod tests;

pub use chunks::VisibleKey;
pub use digest::{SceneBaseline, SceneDigest};
pub use groups::{Group, GroupId};
pub use history::ChangeSet;
#[cfg(test)]
pub(crate) use history::ElementSnapshot;

use crate::catalogue::Snippet;
use crate::model::elements::world_serialize::WorldElementRef;
use crate::model::fast_hash::{FastHashMap, FastHashSet};
use crate::model::{
    connector, interaction, Bounds, ConnectionEnd, Connector, Element, ElementId, Frame, Offset,
    Point, Rect,
};
use chunks::{
    bounds_intersect, chunk_of, chunk_origin, element_bounds, is_oversized, recompute_chunk_bounds,
    touches_chunk_edge, SceneChunk, StoredElement,
};
use groups::default_next_group_id;
use history::{GroupSnapshot, PendingChange};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

static NEXT_SCENE_RENDER_GENERATION: AtomicU32 = AtomicU32::new(0);

#[inline]
pub(super) fn is_box_element(element: &Element) -> bool {
    !matches!(
        element,
        Element::Line(_) | Element::Connector(_) | Element::Freehand(_)
    )
}

#[derive(Debug)]
pub struct Scene {
    chunks: FastHashMap<(i32, i32), SceneChunk>,
    /// Element id -> `(chunk_key, index_in_chunk.elements)` for O(1) lookup.
    locations: FastHashMap<ElementId, ((i32, i32), usize)>,
    oversized: Vec<ElementId>,
    /// Secondary index of [`Element::Frame`] ids so frame queries are O(F) instead of O(N).
    frame_ids: Vec<ElementId>,
    /// Secondary index of [`Element::Connector`] ids so connector sync is O(C) instead of O(N).
    connector_ids: Vec<ElementId>,
    /// Shape id → connectors bound to it. Kept in sync with the stored element
    /// payloads so refreshing a moved shape touches only its own connectors
    /// instead of scanning every element in the document.
    bindings: FastHashMap<ElementId, Vec<ElementId>>,
    /// Member id -> index in `groups` for O(1) group lookup.
    group_of: FastHashMap<ElementId, usize>,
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
    /// Cached `(mutation_version, digest)` so repeated dirty checks at the same
    /// scene revision avoid re-walking chunks.
    digest_cache: Mutex<Option<(u64, SceneDigest)>>,
    pub(crate) next_id: u64,
    pub(crate) groups: Vec<Group>,
    pub(crate) next_group_id: GroupId,
    /// Snippets saved with this document. Local to the open drawing.
    catalogue: Vec<Snippet>,
    pending: Vec<PendingChange>,
    pending_index: FastHashMap<ElementId, usize>,
    groups_before: Option<GroupSnapshot>,
    next_id_before: Option<u64>,
}

impl Clone for Scene {
    fn clone(&self) -> Self {
        Self {
            chunks: self.chunks.clone(),
            locations: self.locations.clone(),
            oversized: self.oversized.clone(),
            frame_ids: self.frame_ids.clone(),
            connector_ids: self.connector_ids.clone(),
            bindings: self.bindings.clone(),
            group_of: self.group_of.clone(),
            next_order: self.next_order,
            next_revision: self.next_revision,
            render_generation: self.render_generation,
            mutation_version: self.mutation_version,
            digest_cache: Mutex::new(None),
            next_id: self.next_id,
            groups: self.groups.clone(),
            next_group_id: self.next_group_id,
            catalogue: self.catalogue.clone(),
            // A clone is a baseline/snapshot of committed state; unsealed
            // journal entries belong only to the live scene.
            pending: Vec::new(),
            pending_index: FastHashMap::default(),
            groups_before: None,
            next_id_before: None,
        }
    }
}

struct SceneElementsRef<'a>(Vec<((i32, i32), &'a StoredElement)>);

impl Serialize for SceneElementsRef<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for &(key, stored) in &self.0 {
            seq.serialize_element(&WorldElementRef {
                element: &stored.element,
                origin: chunk_origin(key),
            })?;
        }
        seq.end()
    }
}

#[derive(Serialize)]
struct SceneFileRef<'a> {
    elements: SceneElementsRef<'a>,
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
            elements: SceneElementsRef(self.ordered_stored()),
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

impl Scene {
    /// Creates an empty scene with no elements (IDs start at 1).
    pub fn new() -> Self {
        Self {
            chunks: FastHashMap::default(),
            locations: FastHashMap::default(),
            oversized: Vec::new(),
            frame_ids: Vec::new(),
            connector_ids: Vec::new(),
            bindings: FastHashMap::default(),
            group_of: FastHashMap::default(),
            next_order: 0,
            next_revision: 0,
            render_generation: NEXT_SCENE_RENDER_GENERATION.fetch_add(1, Ordering::Relaxed),
            mutation_version: 0,
            digest_cache: Mutex::new(None),
            next_id: 1,
            groups: Vec::new(),
            next_group_id: 1,
            catalogue: Vec::new(),
            pending: Vec::new(),
            pending_index: FastHashMap::default(),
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
        scene.rebuild_group_index();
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
        ordered.sort_unstable_by_key(|(order, _)| *order);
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
        selected.sort_unstable_by_key(|(order, _)| *order);
        selected.into_iter().map(|(_, element)| element).collect()
    }

    /// Return the subset of `ids` present in the scene in canvas z-order,
    /// without cloning element geometry.
    pub(crate) fn ordered_ids_for(&self, ids: &[ElementId]) -> Vec<ElementId> {
        let mut selected: Vec<(u64, ElementId)> = ids
            .iter()
            .filter_map(|&id| self.element_order(id).map(|order| (order, id)))
            .collect();
        selected.sort_unstable_by_key(|(order, _)| *order);
        selected.into_iter().map(|(_, id)| id).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.locations.is_empty()
    }

    pub fn contains_element(&self, id: ElementId) -> bool {
        self.locations.contains_key(&id)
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
        self.bump_mutation();
    }

    /// Remove a document-local snippet.
    pub fn remove_snippet(&mut self, id: &str) {
        let before = self.catalogue.len();
        self.catalogue.retain(|snippet| snippet.id != id);
        if self.catalogue.len() != before {
            self.bump_mutation();
        }
    }

    /// Toggle a document-local snippet's starred flag.
    pub fn toggle_snippet_star(&mut self, id: &str) {
        if let Some(snippet) = self.catalogue.iter_mut().find(|snippet| snippet.id == id) {
            snippet.starred = !snippet.starred;
            self.bump_mutation();
        }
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

    #[inline]
    pub(super) fn bump_mutation(&mut self) {
        self.mutation_version = self.mutation_version.wrapping_add(1);
    }

    /// Deterministic 128-bit digest of the scene's persisted world-space state,
    /// memoized per `mutation_version`.
    pub fn content_digest(&self) -> SceneDigest {
        let ver = self.mutation_version;
        if let Ok(guard) = self.digest_cache.lock() {
            if let Some((cached_ver, digest)) = *guard {
                if cached_ver == ver {
                    return digest;
                }
            }
        }
        let digest = digest::compute_scene_digest(self);
        if let Ok(mut guard) = self.digest_cache.lock() {
            *guard = Some((ver, digest));
        }
        digest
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
        let box_element = is_box_element(&stored.element);
        let center = stored.bounds.center();
        let rehome = matches!(stored.element, Element::Connector(_))
            || chunk_of(center) != chunk_of(Point::new(center.x + dx, center.y + dy));
        if rehome {
            let order = stored.order;
            if box_element {
                self.record_move_before(id);
                if let Some(mut element) = self.take_element_raw(id) {
                    element.offset(dx, dy);
                    self.put_element_raw(element, order);
                }
            } else if let Some(mut element) = self.take_element(id) {
                element.offset(dx, dy);
                self.put_element_raw(element, order);
            }
            return;
        }

        if box_element {
            self.record_move_before(id);
        } else {
            self.record_before(id);
        }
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
        ordered.sort_unstable_by_key(|(order, _)| *order);
        ordered
    }

    /// Stored elements with their chunk keys in canvas z-order, without cloning geometry.
    fn ordered_stored(&self) -> Vec<((i32, i32), &StoredElement)> {
        let mut ordered: Vec<_> = self
            .chunks
            .iter()
            .flat_map(|(&key, chunk)| chunk.elements.iter().map(move |stored| (key, stored)))
            .collect();
        ordered.sort_unstable_by_key(|(_, stored)| stored.order);
        ordered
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
        match &element {
            Element::Frame(_) => {
                if let Some(pos) = self.frame_ids.iter().position(|&fid| fid == id) {
                    self.frame_ids.swap_remove(pos);
                }
            }
            Element::Connector(_) => {
                if let Some(pos) = self.connector_ids.iter().position(|&cid| cid == id) {
                    self.connector_ids.swap_remove(pos);
                }
            }
            _ => {}
        }
        self.unindex_bindings(&element);
        element.translate_storage(origin.x, origin.y);
        if oversized {
            if let Some(pos) = self.oversized.iter().position(|&oid| oid == id) {
                self.oversized.swap_remove(pos);
            }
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
        match &element {
            Element::Frame(_) => self.frame_ids.push(id),
            Element::Connector(_) => self.connector_ids.push(id),
            _ => {}
        }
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

    /// Move a box-positioned element directly to `world_pos` and set its z-order
    /// without cloning its payload. Used by undo/redo of move drags.
    pub(super) fn set_box_world_pos_raw(&mut self, id: ElementId, world_pos: Point, order: u64) {
        let Some(&(key, idx)) = self.locations.get(&id) else {
            return;
        };
        let Some(stored) = self.chunks.get(&key).and_then(|c| c.elements.get(idx)) else {
            return;
        };
        let origin = chunk_origin(key);
        let cur_local = stored.element.data().world_point;
        let dx = world_pos.x - (cur_local.x + origin.x);
        let dy = world_pos.y - (cur_local.y + origin.y);
        let old_bounds = stored.bounds;
        let new_center = Point::new(old_bounds.center().x + dx, old_bounds.center().y + dy);
        if chunk_of(new_center) != key {
            if let Some(mut element) = self.take_element_raw(id) {
                element.data_mut().world_point = world_pos;
                self.put_element_raw(element, order);
            }
            return;
        }

        let revision = self.next_revision;
        self.next_revision = self.next_revision.wrapping_add(1);
        self.next_order = self.next_order.max(order.saturating_add(1));
        self.bump_mutation();
        if let Some(chunk) = self.chunks.get_mut(&key) {
            if let Some(stored) = chunk.elements.get_mut(idx) {
                stored.element.data_mut().world_point =
                    Point::new(world_pos.x - origin.x, world_pos.y - origin.y);
                stored.order = order;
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
        self.frame_ids.clear();
        self.connector_ids.clear();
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
        let removed_set: FastHashSet<ElementId> = ids.iter().copied().collect();
        self.record_groups_before();
        for id in ids {
            let _ = self.take_element(*id);
        }
        for group in &mut self.groups {
            group.members.retain(|member| !removed_set.contains(member));
        }
        self.detach_connectors_from(ids, &removed_set);
        self.normalize_groups();
    }

    /// Adds an element to the scene, assigning and returning its unique ID.
    ///
    /// The element's previous ID is overwritten. Newly added [`Frame`] elements
    /// start at the farthest back layer (`LayerOrder::Back`) so they sit behind
    /// any existing canvas content.
    pub fn add_element(&mut self, mut element: Element) -> ElementId {
        self.record_next_id_before();
        let assigned_id = self.next_id;
        element.data_mut().id = assigned_id;
        self.next_id += 1;
        let is_frame = matches!(element, Element::Frame(_));
        if is_frame {
            let needs_order = matches!(&element, Element::Frame(frame) if frame.frame_order == 0);
            let needs_name =
                matches!(&element, Element::Frame(frame) if frame.name.trim().is_empty());
            let next_order = needs_order.then(|| self.next_frame_order());
            let next_num = needs_name.then(|| self.next_frame_number());
            if let Element::Frame(frame) = &mut element {
                if let Some(order) = next_order {
                    frame.frame_order = order;
                }
                if let Some(num) = next_num {
                    frame.name = format!("Frame {num}");
                }
            }
        }
        let order = self.next_order;
        self.put_element(element, order);
        if is_frame {
            self.reorder_selection(&[assigned_id], LayerOrder::Back);
        }
        assigned_id
    }

    /// Move a selection as one z-order block while preserving internal order.
    pub fn reorder_selection(&mut self, ids: &[ElementId], direction: LayerOrder) {
        let selected_set: FastHashSet<ElementId> = self.expand_to_groups(ids).into_iter().collect();
        if selected_set.is_empty() {
            return;
        }

        let elements = self.ordered();
        let selected: Vec<_> = elements
            .iter()
            .filter(|(_, id)| selected_set.contains(id))
            .map(|(_, id)| *id)
            .collect();
        if selected.is_empty() {
            return;
        }

        let first_selected_index = elements
            .iter()
            .position(|(_, id)| selected_set.contains(id))
            .unwrap_or(0);
        let elements_before = elements[..first_selected_index]
            .iter()
            .filter(|(_, id)| !selected_set.contains(id))
            .count();
        let mut remaining: Vec<_> = elements
            .iter()
            .filter(|(_, id)| !selected_set.contains(id))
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerOrder {
    Back,
    Backward,
    Forward,
    Front,
}
