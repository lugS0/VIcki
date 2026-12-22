//! Bounded process-local history for the experimental game event service.
//! Writers serialize with the detector. Readers only copy a batch, never
//! invoke plugin code here or wait on storage from the update thread.
use super::{Slot, TRACKER};
use std::sync::atomic::{AtomicU64, Ordering};

const CAPACITY: usize = 32;
static LATEST: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mutation {
    Committed(Slot),
    Deleted(Slot),
}

#[derive(Clone, Copy)]
pub struct Change {
    pub generation: u64,
    pub loaded: Option<Slot>,
    // Only present on an actual mutation, never on load replay.
    pub mutation: Option<Mutation>,
}

#[derive(Clone, Copy)]
pub struct History {
    entries: [Change; CAPACITY],
    last: u64,
}

impl Default for History {
    fn default() -> Self {
        let unknown = Change {
            generation: 1,
            loaded: None,
            mutation: None,
        };
        Self {
            entries: [unknown; CAPACITY],
            last: 1,
        }
    }
}

impl History {
    pub fn last(&self) -> u64 {
        self.last
    }

    pub fn first(&self) -> u64 {
        (self.last + 1).saturating_sub(CAPACITY as u64).max(1)
    }

    pub fn get(&self, index: u64) -> Option<Change> {
        ((self.first()..=self.last).contains(&index))
            .then(|| self.entries[index as usize % CAPACITY])
    }

    fn push(&mut self, entry: Change) {
        self.last += 1;
        self.entries[self.last as usize % CAPACITY] = entry;
    }

    // A profile change and a commit can share a storage observation.
    // Always invalidate the old load before announcing the destination.
    pub fn record(&mut self, generation: u64, loaded: Option<Slot>, destination: Option<Slot>) {
        self.observe(generation, loaded, destination.map(Mutation::Committed));
    }

    pub fn deleted(&mut self, generation: u64, loaded: Option<Slot>, slot: Slot) {
        self.observe(generation, loaded, Some(Mutation::Deleted(slot)));
    }

    fn observe(&mut self, generation: u64, loaded: Option<Slot>, mutation: Option<Mutation>) {
        if self.entries[self.last as usize % CAPACITY].generation != generation {
            self.push(Change {
                generation,
                loaded,
                mutation: None,
            });
        }
        if mutation.is_some() {
            self.push(Change {
                generation,
                loaded,
                mutation,
            });
        }
    }

    pub(super) fn publish(&self) {
        LATEST.store(self.last, Ordering::Release);
    }
}

/// Subscription boundary, including the current load but excluding prior saves.
pub fn latest() -> u64 {
    LATEST.load(Ordering::Acquire)
}

/// Defer a busy producer to a later update. No guard escapes this function.
pub fn try_history() -> Option<History> {
    if !super::events_enabled() {
        return None;
    }
    TRACKER.try_lock().ok().map(|tracker| tracker.history)
}
