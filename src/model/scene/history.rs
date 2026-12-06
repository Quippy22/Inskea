use super::*;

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

/// Snapshot of one element's contribution to a scene change.
///
/// - `Present { element: None, .. }` means only the z-order changed.
/// - `BoxPos { pos, order }` records a pure translation of a box-positioned
///   element without cloning its payload.
#[derive(Clone, Debug, PartialEq)]
pub enum ElementSnapshot {
    Absent,
    Present {
        element: Option<Box<Element>>,
        order: u64,
    },
    BoxPos {
        pos: Point,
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
pub(super) struct PendingChange {
    pub(super) id: ElementId,
    pub(super) before: ElementSnapshot,
}

#[derive(Clone, Debug)]
pub(super) struct GroupSnapshot {
    pub(super) groups: Vec<Group>,
    pub(super) next_group_id: GroupId,
}

impl Scene {
    /// Capture the state of `id` before its first mutation in this
    /// transaction. Repeated mutations keep the original before-state.
    pub(super) fn record_before(&mut self, id: ElementId) {
        if let Some(&index) = self.pending_index.get(&id) {
            // An order-only or move-only record may be followed by a full
            // content mutation later in the same transaction; upgrade it to a
            // full before snapshot with the original position/order restored.
            match self.pending[index].before {
                ElementSnapshot::Present {
                    element: None,
                    order,
                } => {
                    if let Some(element) = self.element_by_id(id) {
                        self.pending[index].before = ElementSnapshot::Present {
                            element: Some(Box::new(element)),
                            order,
                        };
                    }
                }
                ElementSnapshot::BoxPos { pos, order } => {
                    if let Some(mut element) = self.element_by_id(id) {
                        element.data_mut().world_point = pos;
                        self.pending[index].before = ElementSnapshot::Present {
                            element: Some(Box::new(element)),
                            order,
                        };
                    }
                }
                _ => {}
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

    /// Record a pure translation of a box-positioned element without cloning it.
    pub(super) fn record_move_before(&mut self, id: ElementId) {
        if let Some(&index) = self.pending_index.get(&id) {
            if let ElementSnapshot::Present {
                element: None,
                order,
            } = self.pending[index].before
            {
                if let Some(pos) = self.box_world_pos(id) {
                    self.pending[index].before = ElementSnapshot::BoxPos { pos, order };
                }
            }
            return;
        }
        let Some((pos, order)) = self.box_world_pos_and_order(id) else {
            self.record_before(id);
            return;
        };
        self.pending_index.insert(id, self.pending.len());
        self.pending.push(PendingChange {
            id,
            before: ElementSnapshot::BoxPos { pos, order },
        });
    }

    fn box_world_pos(&self, id: ElementId) -> Option<Point> {
        self.with_element(id, |el, origin| {
            is_box_element(el).then(|| {
                let wp = el.data().world_point;
                Point::new(wp.x + origin.x, wp.y + origin.y)
            })
        })
        .flatten()
    }

    fn box_world_pos_and_order(&self, id: ElementId) -> Option<(Point, u64)> {
        let &(key, idx) = self.locations.get(&id)?;
        let chunk = self.chunks.get(&key)?;
        let element = chunk.elements.get(idx)?;
        if !is_box_element(element) {
            return None;
        }
        let meta = chunk.meta.get(idx)?;
        let origin = chunk_origin(key);
        let wp = element.data().world_point;
        Some((Point::new(wp.x + origin.x, wp.y + origin.y), meta.order))
    }

    /// Record an order-only change without cloning the element.
    pub(super) fn record_order_before(&mut self, id: ElementId) {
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

    pub(super) fn record_groups_before(&mut self) {
        if self.groups_before.is_none() {
            self.groups_before = Some(GroupSnapshot {
                groups: self.groups.clone(),
                next_group_id: self.next_group_id,
            });
        }
    }

    pub(super) fn record_next_id_before(&mut self) {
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
        self.pending_index.clear();
        let groups_before = self.groups_before.take();
        let next_id_before = self.next_id_before.take();

        let mut elements = Vec::new();
        for change in pending {
            let after = match &change.before {
                ElementSnapshot::Present { element: None, .. } => {
                    match self.element_order(change.id) {
                        Some(order) => ElementSnapshot::Present {
                            element: None,
                            order,
                        },
                        None => ElementSnapshot::Absent,
                    }
                }
                ElementSnapshot::BoxPos { .. } => match self.box_world_pos_and_order(change.id) {
                    Some((pos, order)) => ElementSnapshot::BoxPos { pos, order },
                    None => ElementSnapshot::Absent,
                },
                _ => self.element_state(change.id),
            };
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
            self.rebuild_group_index();
            self.bump_mutation();
        }
        if let Some(next_id) = &changes.next_id {
            self.next_id = if forward {
                next_id.after
            } else {
                next_id.before
            };
            self.bump_mutation();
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
            ElementSnapshot::BoxPos { pos, order } => {
                self.set_box_world_pos_raw(id, *pos, *order);
            }
        }
    }

    /// True while the live scene has mutations that have not been sealed.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty() || self.groups_before.is_some() || self.next_id_before.is_some()
    }

    pub fn clear_pending(&mut self) {
        self.pending = Vec::new();
        self.pending_index.clear();
        self.groups_before = None;
        self.next_id_before = None;
    }
}
