use super::state::{CanvasInputs, CanvasState};
use crate::model::{ElementId, Rect, Scene, VisibleKey};
use leptos::*;

/// Caches the overscan visible-element query so smooth panning inside the
/// overscan margin skips spatial chunk lookups, sorting, and allocation.
#[derive(Default)]
struct VisibleWindowCache {
    overscan: Option<Rect>,
    scene_generation: u32,
    scene_version: u64,
    lod_tier: u8,
    subpixel_zoom: f64,
    editing: Option<ElementId>,
    embedded: bool,
    scratch: Vec<VisibleKey>,
    ids: Vec<(ElementId, u32, u64, u8)>,
}

impl VisibleWindowCache {
    fn is_valid(
        &self,
        scene: &Scene,
        view_rect: Rect,
        zoom: f64,
        editing: Option<ElementId>,
        embedded: bool,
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
                && self.editing == editing
                && self.embedded == embedded
                && cached.contains_rect(&view_rect)
                && cached.w <= view_rect.w.max(1.0) * 2.5
                && cached.h <= view_rect.h.max(1.0) * 2.5
        })
    }

    fn update(
        &mut self,
        scene: &Scene,
        view_rect: Rect,
        zoom: f64,
        editing: Option<ElementId>,
        embedded: bool,
    ) -> &[(ElementId, u32, u64, u8)] {
        let gen = scene.render_generation();
        let ver = scene.mutation_version();
        let lod = crate::model::elements::LodTier::from_zoom(zoom).as_u8();
        let pad = (view_rect.w.min(view_rect.h) * 0.25).max(120.0);
        let visible = view_rect.padded(pad);
        scene.visible_keys_into(visible, &mut self.scratch);
        self.ids.clear();
        self.ids.extend(
            self.scratch
                .iter()
                .filter(|entry| {
                    if Some(entry.id) == editing {
                        return embedded;
                    }
                    !crate::model::elements::LodTier::is_subpixel(entry.bounds, zoom)
                })
                .map(|entry| (entry.id, gen, entry.revision, lod)),
        );
        self.overscan = Some(visible);
        self.scene_generation = gen;
        self.scene_version = ver;
        self.lod_tier = lod;
        self.subpixel_zoom = zoom;
        self.editing = editing;
        self.embedded = embedded;
        &self.ids
    }
}

/// The visible set is keyed by identity, revision, and discrete LOD tier.
/// Changing the key replaces only the SVG node whose payload or LOD tier
/// changed, including every member of a multi-element transform. This keeps
/// unchanged visible nodes intact during panning and intra-tier zooming.
pub(super) fn create_visible_ids_memo(
    st: CanvasState,
    props: CanvasInputs,
) -> Memo<Vec<(ElementId, u32, u64, u8)>> {
    let editing_id = st.text_edit.editing_id;
    let editing_embedded = st.text_edit.editing_embedded;
    let screen_size = st.screen_size;
    let cache = std::cell::RefCell::new(VisibleWindowCache::default());
    create_memo(move |prev: Option<&Vec<(ElementId, u32, u64, u8)>>| {
        let editing = editing_id.get();
        let embedded = editing_embedded.get();
        let vp = props.viewport.get();
        let zoom = vp.effective_zoom();
        let view_rect = vp.visible_rect(screen_size.get());
        props.scene.with(|scene| {
            let mut cache = cache.borrow_mut();
            if cache.is_valid(scene, view_rect, zoom, editing, embedded) {
                if let Some(prev) = prev {
                    return prev.clone();
                }
            }
            cache
                .update(scene, view_rect, zoom, editing, embedded)
                .to_vec()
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
        let first: Vec<_> = cache.update(&scene, view1, 1.0, None, false).to_vec();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].0, 1);

        // Small pan inside the overscan margin stays valid.
        let view2 = Rect::new(20.0, 20.0, 400.0, 400.0);
        assert!(cache.is_valid(&scene, view2, 1.0, None, false));

        // Any scene mutation invalidates the cache.
        scene.translate_element(1, 5.0, 0.0);
        assert!(!cache.is_valid(&scene, view2, 1.0, None, false));

        // Refreshing picks up the new revision; panning far brings r2 into view.
        let _ = cache.update(&scene, view2, 1.0, None, false);
        let view3 = Rect::new(450.0, 450.0, 400.0, 400.0);
        assert!(!cache.is_valid(&scene, view3, 1.0, None, false));
        let third = cache.update(&scene, view3, 1.0, None, false);
        assert_eq!(third.iter().map(|e| e.0).collect::<Vec<_>>(), vec![2]);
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
        assert_eq!(low[0].3, crate::model::elements::LodTier::Minimal.as_u8());
    }
}
