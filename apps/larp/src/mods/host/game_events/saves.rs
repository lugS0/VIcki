//! Experimental observations never populate the authoritative SLOT / TICK fields.
use super::*;
use larp_hle::modules::xgamesave::slot_trace::events::{self, Change, History, Mutation};

pub(super) const MASK: u32 = LOAD_OBSERVED | SAVE_COMMITTED | SAVE_DELETED;

// Shared across listener-list edits, but never across subscription tokens.
// Only the update thread advances this cursor.
pub(super) struct Cursor {
    mask: u32,
    first: u64,
    next: AtomicU64,
}

impl Cursor {
    pub(super) fn subscribe(mask: u32) -> Option<Arc<Self>> {
        (mask & MASK != 0).then(|| {
            let first = events::latest();
            Arc::new(Self {
                mask,
                first,
                // A commit-only listener needs no historical load entry.
                next: AtomicU64::new(first + u64::from(mask & LOAD_OBSERVED == 0)),
            })
        })
    }
}

impl Scheduler {
    pub(super) fn dispatch_saves(&self, listeners: &[Listener], sequence: u64) {
        let Some(first) = listeners
            .iter()
            .filter_map(|listener| {
                listener
                    .saves
                    .as_ref()
                    .map(|cursor| cursor.next.load(Relaxed))
            })
            .min()
        else {
            return;
        };
        if first <= events::latest()
            && let Some(history) = events::try_history()
        {
            self.deliver_history(listeners, sequence, &history, first);
        }
    }

    pub(super) fn deliver_history(
        &self,
        listeners: &[Listener],
        sequence: u64,
        history: &History,
        first: u64,
    ) {
        // After a gap, replay only the current load for affected listeners.
        // Never present a suffix of commits as if it were a complete history.
        let start = first.max(history.first());
        if first < start {
            tracing::warn!("save event history overrun, resynchronizing affected subscriptions");
        }
        for index in start..=history.last() {
            let change = history.get(index).expect("retained save observation");
            for listener in listeners {
                let Some(cursor) = &listener.saves else {
                    continue;
                };
                let next = cursor.next.load(Relaxed);
                let gap = next < start;
                if next != index && !(gap && index == history.last()) {
                    continue;
                }
                cursor.next.store(index + 1, Relaxed);
                // A missed deletion cannot be inferred from the current load.
                // Signal uncertainty before replay, even for a brand-new token.
                if gap && cursor.mask & SAVE_DELETED != 0 {
                    let lost = GameEventV1 {
                        size: size_of::<GameEventV1>() as u32,
                        kind: SAVE_DELETED,
                        slot_state: SLOT_UNKNOWN,
                        generation: change.generation,
                        sequence,
                        scope: 0,
                        slot: [0; 8],
                        reserved: 0,
                    };
                    if !self.invoke(listener, &lost) {
                        return;
                    }
                }
                let event = notification(change, sequence, gap || index == cursor.first);
                if cursor.mask & event.kind != 0 && !self.invoke(listener, &event) {
                    return;
                }
            }
        }
    }
}

fn notification(change: Change, sequence: u64, replay: bool) -> GameEventV1 {
    let (kind, slot_state, identity) = match change.mutation {
        Some(Mutation::Committed(slot)) if !replay => (SAVE_COMMITTED, SLOT_COMMITTED, Some(slot)),
        Some(Mutation::Deleted(slot)) if !replay => (SAVE_DELETED, SLOT_DELETED, Some(slot)),
        _ => (
            LOAD_OBSERVED,
            if change.loaded.is_some() {
                SLOT_INFERRED
            } else {
                SLOT_UNKNOWN
            },
            change.loaded,
        ),
    };
    GameEventV1 {
        size: size_of::<GameEventV1>() as u32,
        kind,
        sequence,
        generation: change.generation,
        scope: identity.map_or(0, |slot| slot.scope),
        slot_state,
        reserved: 0,
        slot: identity.map_or([0; 8], |slot| slot.name),
    }
}

#[cfg(test)]
#[test]
fn late_subscription_at_a_commit_replays_the_load_only() {
    use larp_hle::modules::xgamesave::slot_trace::Slot;
    let source = Slot {
        scope: 7,
        name: *b"SARC0002",
    };
    let destination = Slot {
        scope: 7,
        name: *b"SARC0003",
    };
    let change = Change {
        generation: 5,
        loaded: Some(source),
        mutation: Some(Mutation::Committed(destination)),
    };
    let replay = notification(change, 11, true);
    assert_eq!(replay.kind, LOAD_OBSERVED);
    assert_eq!(replay.slot_state, SLOT_INFERRED);
    assert_eq!(replay.scope, source.scope);
    assert_eq!(replay.slot, source.name);
    let write = notification(change, 11, false);
    assert_eq!(write.kind, SAVE_COMMITTED);
    assert_eq!(write.slot, destination.name);
    assert_eq!(write.generation, replay.generation);
    let deletion = Change {
        mutation: Some(Mutation::Deleted(destination)),
        ..change
    };
    let replay = notification(deletion, 12, true);
    assert_eq!((replay.kind, replay.slot), (LOAD_OBSERVED, source.name));
    let removed = notification(deletion, 12, false);
    assert_eq!(
        (removed.kind, removed.slot_state, removed.slot),
        (SAVE_DELETED, SLOT_DELETED, destination.name)
    );
}
