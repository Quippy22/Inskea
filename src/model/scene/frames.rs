use super::*;

impl Scene {
    /// Number of [`Frame`] elements currently in the scene (O(1) via `frame_ids`).
    #[inline]
    pub fn frame_count(&self) -> usize {
        self.frame_ids.len()
    }

    /// Next 1-based `frame_order` index for a newly added frame (O(F)).
    pub fn next_frame_order(&self) -> u32 {
        self.frame_ids
            .iter()
            .filter_map(|&id| {
                self.stored_element(id)
                    .and_then(|stored| match &stored.element {
                        Element::Frame(f) => Some(f.frame_order),
                        _ => None,
                    })
            })
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    /// Next unused default number `N` for `"Frame N"` (O(F)).
    pub fn next_frame_number(&self) -> u32 {
        let frame_count = self.frame_ids.len() as u32;
        if frame_count == 0 {
            return 1;
        }
        let mut taken =
            FastHashSet::with_capacity_and_hasher(self.frame_ids.len(), Default::default());
        for &id in &self.frame_ids {
            let Some(stored) = self.stored_element(id) else {
                continue;
            };
            let Element::Frame(f) = &stored.element else {
                continue;
            };
            let bytes = f.name.as_bytes();
            if bytes.len() > 6 && bytes[..6].eq_ignore_ascii_case(b"frame ") {
                let rest = &bytes[6..];
                if rest[0].is_ascii_digit()
                    && (rest.len() == 1 || rest[0] != b'0')
                    && rest.iter().all(u8::is_ascii_digit)
                {
                    if let Ok(num) = std::str::from_utf8(rest).unwrap_or("").parse::<u32>() {
                        taken.insert(num);
                    }
                }
            }
        }

        let mut n = frame_count.saturating_add(1);
        while taken.contains(&n) {
            n = n.saturating_add(1);
        }
        n
    }

    /// All [`Frame`] elements in the scene sorted by their page order (`frame_order`, then `id`),
    /// with world-space coordinates materialized (O(F log F)).
    pub fn frames_ordered(&self) -> Vec<Frame> {
        let mut frames: Vec<Frame> = Vec::with_capacity(self.frame_ids.len());
        for &id in &self.frame_ids {
            if let Some(frame) = self.with_element(id, |el, origin| {
                let Element::Frame(f) = el else {
                    return None;
                };
                let mut frame = f.as_ref().clone();
                frame.offset(origin.x, origin.y);
                Some(frame)
            }) {
                if let Some(frame) = frame {
                    frames.push(frame);
                }
            }
        }
        frames.sort_unstable_by_key(|f| (f.frame_order, f.data.id));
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
    /// renumbering `frame_order` (`1..=N`) across all frames (O(F log F)).
    pub fn reorder_frame(&mut self, frame_id: ElementId, new_index: usize) {
        let mut frame_keys: Vec<(u32, ElementId)> = self
            .frame_ids
            .iter()
            .filter_map(|&id| {
                self.stored_element(id)
                    .and_then(|stored| match &stored.element {
                        Element::Frame(f) => Some((f.frame_order, f.data.id)),
                        _ => None,
                    })
            })
            .collect();
        frame_keys.sort_unstable();
        let mut ordered_ids: Vec<ElementId> = frame_keys.into_iter().map(|(_, id)| id).collect();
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
}
