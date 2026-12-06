use super::*;

pub type GroupId = u64;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Group {
    /// Stable identity for this group, independent of its member elements.
    #[serde(default)]
    pub id: GroupId,
    /// Member element ids, in the order they were grouped.
    pub members: Vec<ElementId>,
}

pub(super) fn default_next_group_id() -> GroupId {
    1
}

impl Scene {
    /// Assign IDs to legacy or duplicated groups loaded from older files.
    pub fn ensure_group_ids(&mut self) {
        self.record_groups_before();
        let mut next = self.next_group_id.max(1);
        let mut used = HashSet::with_capacity(self.groups.len());
        for group in &mut self.groups {
            if group.id == 0 || used.contains(&group.id) {
                group.id = next;
                next += 1;
            }
            used.insert(group.id);
            next = next.max(group.id.saturating_add(1));
        }
        self.next_group_id = next;
        self.bump_mutation();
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
        self.bump_mutation();
    }

    /// The group that contains `id`, if any.
    pub fn group_containing(&self, id: ElementId) -> Option<&Group> {
        self.groups.iter().find(|g| g.members.contains(&id))
    }

    /// Groups restricted to members present in `ids`, keeping only groups with
    /// at least two selected members.
    pub fn groups_for_ids(&self, ids: &[ElementId]) -> Vec<Group> {
        if self.groups.is_empty() || ids.len() < 2 {
            return Vec::new();
        }
        let id_set: HashSet<ElementId> = ids.iter().copied().collect();
        self.groups
            .iter()
            .filter_map(|group| {
                let members: Vec<ElementId> = group
                    .members
                    .iter()
                    .copied()
                    .filter(|member| id_set.contains(member))
                    .collect();
                (members.len() >= 2).then_some(Group {
                    id: group.id,
                    members,
                })
            })
            .collect()
    }

    /// Expand `ids` to full groups: every id belonging to a group brings all its members.
    pub fn expand_to_groups(&self, ids: &[ElementId]) -> Vec<ElementId> {
        let mut seen = HashSet::with_capacity(ids.len());
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            if let Some(g) = self.group_containing(id) {
                for &m in &g.members {
                    if seen.insert(m) {
                        out.push(m);
                    }
                }
            } else if seen.insert(id) {
                out.push(id);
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
        let member_set: HashSet<ElementId> = members.iter().copied().collect();
        self.groups
            .retain(|g| !g.members.iter().any(|m| member_set.contains(m)));
        let id = self.next_group_id;
        self.next_group_id += 1;
        self.groups.push(Group { id, members });
        self.bump_mutation();
    }

    /// Remove every group containing any of `ids`, returning the affected member ids.
    pub fn remove_groups_containing(&mut self, ids: &[ElementId]) -> Vec<ElementId> {
        self.record_groups_before();
        let id_set: HashSet<ElementId> = ids.iter().copied().collect();
        let mut removed = Vec::new();
        self.groups.retain(|g| {
            let hit = g.members.iter().any(|m| id_set.contains(m));
            if hit {
                removed.extend(g.members.iter().copied());
            }
            !hit
        });
        self.normalize_groups();
        removed
    }
}
