use crate::model::{ChangeSet, Scene};
use leptos::*;
use std::collections::VecDeque;
use std::rc::Rc;

const MAX_UNDO_ENTRIES: usize = 100;

fn push_capped(stack: RwSignal<VecDeque<ChangeSet>>, changes: ChangeSet) {
    stack.update(|s| {
        s.push_back(changes);
        if s.len() > MAX_UNDO_ENTRIES {
            s.pop_front();
        }
    });
}

fn seal_pending(scene: RwSignal<Scene>) -> (bool, Option<ChangeSet>) {
    let had_pending = scene.with_untracked(|s| s.has_pending());
    let mut sealed = None;
    if had_pending {
        scene.update(|s| sealed = s.seal_pending());
    }
    (had_pending, sealed)
}

/// Undo/redo history bound to the active [`Scene`] signal.
#[derive(Clone, Copy)]
pub struct History {
    scene: RwSignal<Scene>,
    undo_stack: RwSignal<VecDeque<ChangeSet>>,
    redo_stack: RwSignal<Vec<ChangeSet>>,
}

impl History {
    pub fn new(scene: RwSignal<Scene>) -> Self {
        Self {
            scene,
            undo_stack: create_rw_signal(VecDeque::new()),
            redo_stack: create_rw_signal(Vec::new()),
        }
    }

    pub fn push_snapshot_cb(&self) -> Rc<dyn Fn()> {
        let this = *self;
        Rc::new(move || {
            let (_, sealed) = seal_pending(this.scene);
            if let Some(changes) = sealed {
                push_capped(this.undo_stack, changes);
            }
            this.redo_stack.set(Vec::new());
        })
    }

    /// Aborted interactions usually restore the scene themselves, leaving an
    /// empty net change. If something did change (for example, emptying an
    /// existing text), seal it so undo can restore it.
    pub fn discard_snapshot_cb(&self) -> Rc<dyn Fn()> {
        let this = *self;
        Rc::new(move || {
            let (_, sealed) = seal_pending(this.scene);
            if let Some(changes) = sealed {
                push_capped(this.undo_stack, changes);
                this.redo_stack.set(Vec::new());
            }
        })
    }

    pub fn reset_cb(&self) -> Rc<dyn Fn()> {
        let this = *self;
        Rc::new(move || {
            this.undo_stack.set(VecDeque::new());
            this.redo_stack.set(Vec::new());
            this.scene.update(|s| s.clear_pending());
        })
    }

    pub fn undo(&self) {
        let (had_pending, sealed) = seal_pending(self.scene);
        if let Some(changes) = sealed {
            push_capped(self.undo_stack, changes);
        } else if had_pending {
            // The interaction touched elements but had no net effect.
            return;
        }

        let mut previous = None;
        self.undo_stack.update(|s| previous = s.pop_back());
        if let Some(changes) = previous {
            self.scene.update(|s| s.apply_change_set(&changes, false));
            self.redo_stack.update(|s| s.push(changes));
        }
    }

    pub fn redo(&self) {
        let mut next = None;
        self.redo_stack.update(|s| next = s.pop());
        if let Some(changes) = next {
            self.scene.update(|s| s.apply_change_set(&changes, true));
            push_capped(self.undo_stack, changes);
        }
    }

    /// Pending changes are not on the undo stack yet; include them so the
    /// button enables as soon as an action starts.
    pub fn can_undo(&self) -> Signal<bool> {
        let this = *self;
        Signal::derive(move || {
            this.undo_stack.with(|s| !s.is_empty()) || this.scene.with(|s| s.has_pending())
        })
    }

    pub fn can_redo(&self) -> Signal<bool> {
        let this = *self;
        Signal::derive(move || this.redo_stack.with(|s| !s.is_empty()))
    }
}
