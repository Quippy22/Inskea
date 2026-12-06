use super::state::{CanvasInputs, CanvasState};
use crate::model::{ElementId, Rect, Scene, VisibleKey};
use leptos::*;
use std::rc::Rc;

pub(super) const EDIT_MODE_NORMAL: u8 = 0;
pub(super) const EDIT_MODE_HIDDEN_TEXT: u8 = 1;
pub(super) const EDIT_MODE_EMBEDDED: u8 = 2;

/// Pack a discrete LOD tier (low 4 bits) and edit mode (high 4 bits) into a
/// single `u8` key component so normal visible elements need zero per-element
/// reactive memos.
#[inline]
pub(super) const fn pack_render_flags(lod: u8, edit_mode: u8) -> u8 {
    (lod & 0x0f) | (edit_mode << 4)
}

#[inline]
pub(super) const fn unpack_render_flags(flags: u8) -> (u8, u8) {
    (flags & 0x0f, flags >> 4)
}

pub(super) type VisibleItem = (ElementId, u32, u64, u8);

/// Cheaply cloneable, generation-stamped snapshot of visible element keys.
///
/// `PartialEq` compares only the monotonic `generation`, so overscan cache hits
/// during panning avoid both cloning the underlying `Vec` and O(N) comparisons
/// inside `create_memo`.
#[derive(Clone, Debug)]
pub(super) struct VisibleList {
    generation: u64,
    items: Rc<Vec<VisibleItem>>,
}

impl Default for VisibleList {
    fn default() -> Self {
        Self {
            generation: 0,
            items: Rc::new(Vec::new()),
        }
    }
}

impl PartialEq for VisibleList {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation
    }
}

impl Eq for VisibleList {}

pub(super) struct VisibleListIter {
    items: Rc<Vec<VisibleItem>>,
    index: usize,
}

impl Iterator for VisibleListIter {
    type Item = VisibleItem;

    fn next(&mut self) -> Option<Self::Item> {
        let item = *self.items.get(self.index)?;
        self.index += 1;
        Some(item)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.items.len().saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for VisibleListIter {}

impl IntoIterator for VisibleList {
    type Item = VisibleItem;
    type IntoIter = VisibleListIter;

    fn into_iter(self) -> Self::IntoIter {
        VisibleListIter {
            items: self.items,
            index: 0,
        }
    }
}

/// Caches the overscan visible-element query so smooth panning inside the
/// overscan margin skips spatial chunk lookups, sorting, and allocation.
#[derive(Default)]
struct VisibleWindowCache {
    overscan: Option<Rect>,
    scene_generation: u32,
    scene_version: u64,
    lod_tier: u8,
    subpixel_zoom: f64,
    editing_id: Option<ElementId>,
    editing_embedded: bool,
    scratch: Vec<VisibleKey>,
    next_ids: Vec<VisibleItem>,
    snapshot: VisibleList,
}

impl VisibleWindowCache {
    fn is_valid(
        &self,
        scene: &Scene,
        view_rect: Rect,
        zoom: f64,
        editing_id: Option<ElementId>,
        editing_embedded: bool,
    ) -> bool {
        let lod = crate::model::elements::LodTier::from_zoom(zoom).as_u8();
        let zoom_ok = if zoom >= crate::model::elements::LodTier::FULL_DETAIL_ZOOM {
            self.lod_tier == lod
        } else {
            self.lod_tier == lod
                && self.subpixel_zoom > 0.0
                && (zoom - self.subpixel_zoom).abs() / self.subpixel_zoom <= 0.12
        };
        self.overscan.is_some_and(|cached| {
            zoom_ok
                && self.scene_generation == scene.render_generation()
                && self.scene_version == scene.mutation_version()
                && self.editing_id == editing_id
                && self.editing_embedded == editing_embedded
                && cached.contains_rect(&view_rect)
                && cached.w <= view_rect.w.max(1.0) * 2.5
                && cached.h <= view_rect.h.max(1.0) * 2.5
        })
    }

    fn query(
        &mut self,
        scene: &Scene,
        view_rect: Rect,
        zoom: f64,
        editing_id: Option<ElementId>,
        editing_embedded: bool,
    ) -> VisibleList {
        if self.is_valid(scene, view_rect, zoom, editing_id, editing_embedded) {
            return self.snapshot.clone();
        }
        self.update(scene, view_rect, zoom, editing_id, editing_embedded);
        self.snapshot.clone()
    }

    fn update(
        &mut self,
        scene: &Scene,
        view_rect: Rect,
        zoom: f64,
        editing_id: Option<ElementId>,
        editing_embedded: bool,
    ) -> &[VisibleItem] {
        let gen = scene.render_generation();
        let ver = scene.mutation_version();
        let lod = crate::model::elements::LodTier::from_zoom(zoom).as_u8();
        let pad = (view_rect.w.min(view_rect.h) * 0.25).max(120.0);
        let visible = view_rect.padded(pad);
        scene.visible_keys_into(visible, &mut self.scratch);
        let active_edit_mode = if editing_embedded {
            EDIT_MODE_EMBEDDED
        } else {
            EDIT_MODE_HIDDEN_TEXT
        };
        self.next_ids.clear();
        self.next_ids.extend(
            self.scratch
                .iter()
                .filter(|entry| !crate::model::elements::LodTier::is_subpixel(entry.bounds, zoom))
                .map(|entry| {
                    let edit_mode = if editing_id == Some(entry.id) {
                        active_edit_mode
                    } else {
                        EDIT_MODE_NORMAL
                    };
                    (
                        entry.id,
                        gen,
                        entry.revision,
                        pack_render_flags(lod, edit_mode),
                    )
                }),
        );
        if *self.snapshot.items != self.next_ids {
            self.snapshot = VisibleList {
                generation: self.snapshot.generation.wrapping_add(1),
                items: Rc::new(self.next_ids.clone()),
            };
        }
        self.overscan = Some(visible);
        self.scene_generation = gen;
        self.scene_version = ver;
        self.lod_tier = lod;
        self.subpixel_zoom = zoom;
        self.editing_id = editing_id;
        self.editing_embedded = editing_embedded;
        &self.snapshot.items
    }
}

/// The visible set is keyed by identity, revision, discrete LOD tier, and active
/// edit state. Changing the key replaces only the SVG node whose payload, LOD,
/// or edit state changed, so non-edited elements require zero per-element memos.
pub(super) fn create_visible_ids_memo(st: CanvasState, props: CanvasInputs) -> Memo<VisibleList> {
    let screen_size = st.screen_size;
    let editing_id = st.text_edit.editing_id;
    let editing_embedded = st.text_edit.editing_embedded;
    let cache = std::cell::RefCell::new(VisibleWindowCache::default());
    create_memo(move |_| {
        let vp = props.viewport.get();
        let zoom = vp.effective_zoom();
        let view_rect = vp.visible_rect(screen_size.get());
        let edit_id = editing_id.get();
        let edit_embedded = edit_id.is_some() && editing_embedded.get();
        props.scene.with(|scene| {
            cache
                .borrow_mut()
                .query(scene, view_rect, zoom, edit_id, edit_embedded)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::elements::rect::Rectangle;
    use crate::model::elements::FromDrag;
    use crate::model::{Color, Element, Point};

    #[test]
    fn visible_window_cache_reuses_within_overscan_and_invalidates_on_mutation() {
        let mut scene = Scene::new();
        let r1 = Rectangle::from_drag(
            Point::new(10.0, 10.0),
            Point::new(60.0, 60.0),
            Color::default(),
            false,
        );
        let r2 = Rectangle::from_drag(
            Point::new(800.0, 800.0),
            Point::new(850.0, 850.0),
            Color::default(),
            false,
        );
        scene.add_element(Element::Rectangle(r1));
        scene.add_element(Element::Rectangle(r2));

        let mut cache = VisibleWindowCache::default();
        let view1 = Rect::new(0.0, 0.0, 400.0, 400.0);
        assert!(!cache.is_valid(&scene, view1, 1.0, None, false));
        let first = cache.query(&scene, view1, 1.0, None, false);
        assert_eq!(first.items.len(), 1);
        assert_eq!(first.items[0].0, 1);

        // Small pan inside the overscan margin stays valid and reuses the Rc + generation.
        let view2 = Rect::new(20.0, 20.0, 400.0, 400.0);
        assert!(cache.is_valid(&scene, view2, 1.0, None, false));
        let second = cache.query(&scene, view2, 1.0, None, false);
        assert_eq!(second, first);
        assert_eq!(second.generation, first.generation);
        assert!(Rc::ptr_eq(&second.items, &first.items));

        // Any scene mutation invalidates the cache and bumps generation when visible keys change.
        scene.translate_element(1, 5.0, 0.0);
        assert!(!cache.is_valid(&scene, view2, 1.0, None, false));
        let mutated = cache.query(&scene, view2, 1.0, None, false);
        assert_ne!(mutated, first);
        assert_eq!(mutated.generation, first.generation + 1);

        // Mutating an off-screen element invalidates the cache window, but keeps
        // generation and Rc allocation stable when the visible set is unchanged.
        scene.translate_element(2, 5.0, 0.0);
        assert!(!cache.is_valid(&scene, view2, 1.0, None, false));
        let offscreen = cache.query(&scene, view2, 1.0, None, false);
        assert_eq!(offscreen, mutated);
        assert_eq!(offscreen.generation, mutated.generation);
        assert!(Rc::ptr_eq(&offscreen.items, &mutated.items));

        // Entering embedded edit on element 1 updates only its flags without touching others.
        let editing = cache.query(&scene, view2, 1.0, Some(1), true);
        assert_ne!(editing, offscreen);
        assert_eq!(
            unpack_render_flags(editing.items[0].3).1,
            EDIT_MODE_EMBEDDED
        );

        // Panning far brings r2 into view and bumps generation.
        let view3 = Rect::new(450.0, 450.0, 400.0, 400.0);
        assert!(!cache.is_valid(&scene, view3, 1.0, None, false));
        let third = cache.query(&scene, view3, 1.0, None, false);
        assert_ne!(third, editing);
        assert_eq!(third.into_iter().map(|e| e.0).collect::<Vec<_>>(), vec![2]);
    }

    #[test]
    fn visible_window_cache_skips_subpixel_elements_at_low_zoom() {
        let mut scene = Scene::new();
        let tiny = Rectangle::from_drag(
            Point::new(10.0, 10.0),
            Point::new(13.0, 13.0),
            Color::default(),
            false,
        );
        let large = Rectangle::from_drag(
            Point::new(50.0, 50.0),
            Point::new(250.0, 250.0),
            Color::default(),
            false,
        );
        scene.add_element(Element::Rectangle(tiny));
        scene.add_element(Element::Rectangle(large));

        let mut cache = VisibleWindowCache::default();
        let view = Rect::new(0.0, 0.0, 2000.0, 2000.0);
        // At 1.0x zoom both are visible.
        assert_eq!(cache.update(&scene, view, 1.0, None, false).len(), 2);
        // At 0.1x zoom, the 3x3 tiny rect (0.3px on screen) is culled.
        let low = cache.update(&scene, view, 0.1, None, false);
        assert_eq!(low.len(), 1);
        assert_eq!(low[0].0, 2);
        assert_eq!(
            unpack_render_flags(low[0].3).0,
            crate::model::elements::LodTier::Minimal.as_u8()
        );
    }
}
