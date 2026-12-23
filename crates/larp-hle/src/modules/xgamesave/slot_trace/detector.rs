//! Observations only. A pattern of delivered reads and a nearby clock load
//! are evidence for diagnostics, never permission to select or write a save.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub scope: u64,
    pub name: [u8; 8],
}

#[derive(Clone, Copy, Default)]
pub(super) struct Parts {
    pub header: bool,
    pub data: bool,
    pub other: bool,
}

impl Parts {
    pub fn classify(blobs: &[(String, Vec<u8>)]) -> Self {
        let mut parts = Self::default();
        for (name, bytes) in blobs {
            match name.as_str() {
                "Save Game Header" if !parts.header && !bytes.is_empty() => parts.header = true,
                "Save Game Data" if !parts.data && !bytes.is_empty() => parts.data = true,
                // Extra, duplicate or empty blobs make this read ambiguous.
                _ => parts.other = true,
            }
        }
        parts
    }
}

// The measured pattern is two header reads followed by header + data.
// Require proximity at each boundary. This is evidence for a shadow
// tracker, not a title acceptance signal or a timeout for the game.
const WINDOW: Duration = Duration::from_secs(1);

struct Burst {
    start: Instant,
    slot: Slot,
    count: u8,
    matches: bool,
}

struct Evidence {
    sequence: u64,
    at: Instant,
    slot: Slot,
}

#[derive(Clone, Copy)]
pub(super) struct Snapshot {
    pub generation: u64,
    pub loaded: Option<Slot>,
    pub destination: Option<Slot>,
    pub commit_seq: Option<u64>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            generation: 1,
            loaded: None,
            destination: None,
            commit_seq: None,
        }
    }
}

#[derive(Default)]
pub(super) struct Detector {
    scope: Option<u64>,
    burst: Option<Burst>,
    candidate: Option<Evidence>,
    pending: Option<Evidence>,
    state: Snapshot,
}

impl Detector {
    pub fn snapshot(&self) -> Snapshot {
        self.state
    }

    fn invalidate(&mut self) {
        self.pending = None;
        self.state.loaded = None;
        self.state.generation += 1;
    }

    pub(super) fn same_scope(&self, slot: Slot) -> bool {
        self.scope.is_none_or(|scope| scope == slot.scope)
    }

    fn select_scope(&mut self, slot: Slot) {
        if self
            .scope
            .replace(slot.scope)
            .is_some_and(|old| old != slot.scope)
        {
            self.clear_reads();
            self.invalidate();
            self.state.destination = None;
            self.state.commit_seq = None;
        }
    }

    fn clear_reads(&mut self) {
        self.candidate = None;
        self.burst = None;
    }

    pub fn sync_read(&mut self, slot: Slot) {
        self.select_scope(slot);
        self.clear_reads();
        self.pending = None;
    }

    pub fn delivered(
        &mut self,
        sequence: u64,
        now: Instant,
        slot: Slot,
        parts: Parts,
    ) -> (bool, bool) {
        self.select_scope(slot);
        self.pending = None;
        self.candidate = None;
        if self
            .burst
            .as_ref()
            .is_none_or(|b| b.slot != slot || now.duration_since(b.start) > WINDOW)
        {
            self.burst = Some(Burst {
                start: now,
                slot,
                count: 0,
                matches: true,
            });
        }
        let b = self.burst.as_mut().unwrap();
        b.count = b.count.saturating_add(1);
        let triple = b.count == 3;
        b.matches &= parts.header && !parts.other && parts.data == triple;
        if triple && b.matches {
            self.candidate = Some(Evidence {
                sequence,
                at: now,
                slot,
            });
        }
        (triple, self.candidate.is_some())
    }

    // Consume the candidate once. Keep the entry sequence separate from
    // the generation so an old return cannot finish a newer attempt.
    pub fn before_load(&mut self, entry: u64, now: Instant) -> Option<u64> {
        self.invalidate();
        self.burst = None;
        let read = self
            .candidate
            .take()
            .filter(|c| now.duration_since(c.at) <= WINDOW)?;
        self.pending = Some(Evidence {
            sequence: entry,
            at: now,
            slot: read.slot,
        });
        Some(read.sequence)
    }

    pub fn after_load(&mut self, entry: Option<u64>, now: Instant) {
        // Never carry a whole or partial burst across a return, even
        // if an intervening read invalidated the original attempt.
        self.clear_reads();
        let Some(pending) = &self.pending else { return };
        if Some(pending.sequence) != entry {
            return;
        }
        if now.duration_since(pending.at) <= WINDOW {
            self.state.loaded = Some(pending.slot);
            self.state.generation += 1;
        }
        self.pending = None;
    }

    // A clock save may occur twice, or without a corresponding write.
    pub fn after_save(&mut self) {
        self.clear_reads();
        self.pending = None;
    }

    pub fn deleted(&mut self, slot: Slot) {
        self.select_scope(slot);
        self.after_save();
        if self.state.loaded == Some(slot) {
            self.invalidate();
        }
        if self.state.destination == Some(slot) {
            self.state.destination = None;
            self.state.commit_seq = None;
        }
    }

    pub fn commit(&mut self, sequence: u64, slot: Slot, writes_data: bool) {
        self.select_scope(slot);
        self.after_save();
        if writes_data {
            self.state.destination = Some(slot);
            self.state.commit_seq = Some(sequence);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Slot = Slot {
        scope: 1,
        name: *b"SARC0000",
    };
    const B: Slot = Slot {
        scope: 1,
        name: *b"SARC0002",
    };
    const OTHER: Slot = Slot { scope: 2, ..A };
    const H: Parts = Parts {
        header: true,
        data: false,
        other: false,
    };
    const BOTH: Parts = Parts { data: true, ..H };

    #[test]
    fn deletion_cancels_pending_reads_and_invalidates_only_the_matching_load() {
        let mut d = Detector::default();
        let t = Instant::now();
        read(&mut d, 1, t, A);
        d.before_load(4, t);
        d.after_load(Some(4), t);
        d.commit(6, B, true);
        d.deleted(B);
        assert_eq!(d.state.loaded, Some(A));
        assert_eq!(d.state.generation, 3);
        assert!(d.state.destination.is_none() && d.state.commit_seq.is_none());
        d.deleted(A);
        assert_eq!(d.state.generation, 4);
        assert!(d.state.loaded.is_none());
        read(&mut d, 9, t, A);
        d.before_load(12, t);
        d.deleted(A);
        d.after_load(Some(12), t);
        assert!(d.state.loaded.is_none());
        d.deleted(OTHER);
        assert_eq!(d.state.generation, 6);
    }

    fn read(d: &mut Detector, n: u64, t: Instant, slot: Slot) {
        for (i, parts) in [H, H, BOTH].into_iter().enumerate() {
            assert_eq!(d.delivered(n + i as u64, t, slot, parts), (i == 2, i == 2));
        }
    }

    fn start(d: &mut Detector, n: u64, t: Instant, slot: Slot) {
        read(d, n, t, slot);
        assert_eq!(d.before_load(n + 3, t), Some(n + 2));
        assert_eq!(d.snapshot().loaded, None);
    }

    #[test]
    fn preview_and_menu_cannot_select_and_reload_advances_generation() {
        let t = Instant::now();
        let mut d = Detector::default();
        read(&mut d, 1, t, A);
        assert_eq!(d.snapshot().loaded, None);
        d.sync_read(A);
        for (i, slot) in [A, B, A, B].into_iter().enumerate() {
            assert_eq!(d.delivered(5 + i as u64, t, slot, H), (false, false));
        }
        assert_eq!(d.before_load(9, t), None);
        d.after_load(Some(9), t);
        assert_eq!(d.snapshot().loaded, None);

        let mut generation = d.snapshot().generation;
        for (i, slot) in [A, B, B, A].into_iter().enumerate() {
            let n = 11 + 5 * i as u64;
            start(&mut d, n, t, slot);
            d.after_load(Some(n + 3), t);
            assert_eq!(d.snapshot().loaded, Some(slot));
            assert!(d.snapshot().generation > generation);
            generation = d.snapshot().generation;
            d.after_load(Some(n + 3), t);
            d.sync_read(B);
            assert_eq!(d.snapshot().generation, generation);
            assert_eq!(d.snapshot().loaded, Some(slot));
        }
    }

    #[test]
    fn require_the_exact_read_pattern_and_reject_intervening_copies() {
        let t = Instant::now();
        let other = Parts::classify(&[("unexpected".into(), vec![1])]);
        for parts in [
            [H, H, H],
            [H, BOTH, H],
            [BOTH, H, BOTH],
            [H, other, BOTH],
            [
                H,
                H,
                Parts {
                    other: true,
                    ..BOTH
                },
            ],
            [
                H,
                H,
                Parts {
                    header: false,
                    ..BOTH
                },
            ],
        ] {
            let mut d = Detector::default();
            for (i, p) in parts.into_iter().enumerate() {
                assert_eq!(d.delivered(i as u64 + 1, t, A, p), (i == 2, false));
            }
            assert_eq!(d.before_load(4, t), None);
        }
        let mut d = Detector::default();
        read(&mut d, 1, t, A);
        d.delivered(4, t, A, H);
        assert_eq!(d.before_load(5, t), None);
    }

    #[test]
    fn expire_slow_reads_and_late_clock_edges() {
        let now = Instant::now();
        let later = now + WINDOW + Duration::from_millis(1);
        let mut d = Detector::default();
        d.delivered(1, now, A, H);
        d.delivered(2, now, A, H);
        assert_eq!(d.delivered(3, later, A, BOTH), (false, false));
        d.sync_read(A);
        read(&mut d, 4, later, A);
        assert_eq!(
            d.before_load(7, later + WINDOW + Duration::from_millis(1)),
            None
        );
        let mut d = Detector::default();
        start(&mut d, 1, now, A);
        d.after_load(Some(4), later);
        assert_eq!(d.snapshot().loaded, None);
    }

    #[test]
    fn superseded_or_unpaired_returns_cannot_finish_the_new_attempt() {
        let mut d = Detector::default();
        let t = Instant::now();
        start(&mut d, 1, t, A);
        start(&mut d, 5, t, B);
        d.after_load(Some(4), t);
        d.after_load(None, t);
        assert_eq!(d.snapshot().loaded, None);
        d.after_load(Some(8), t);
        d.after_load(Some(4), t);
        assert_eq!(d.snapshot().loaded, Some(B));
        assert_eq!(d.before_load(11, t), None);
        d.after_load(Some(11), t);
        assert_eq!(d.snapshot().loaded, None);
    }

    #[test]
    fn provider_changes_invalidate_reads_attempts_and_both_identities() {
        let t = Instant::now();
        let mut d = Detector::default();
        d.delivered(1, t, A, H);
        d.delivered(2, t, A, H);
        assert_eq!(d.delivered(3, t, OTHER, BOTH), (false, false));
        start(&mut d, 4, t, A);
        d.sync_read(OTHER);
        d.after_load(Some(7), t);
        assert_eq!(d.snapshot().loaded, None);
        start(&mut d, 10, t, A);
        d.after_load(Some(13), t);
        d.commit(15, A, true);
        d.sync_read(OTHER);
        assert_eq!(d.snapshot().loaded, None);
        assert_eq!(d.snapshot().destination, None);
        assert_eq!(d.snapshot().commit_seq, None);
    }

    #[test]
    fn save_as_tracks_only_data_commits_and_never_relabels_a_load() {
        let mut d = Detector::default();
        let t = Instant::now();
        start(&mut d, 1, t, A);
        d.after_load(Some(4), t);
        let generation = d.snapshot().generation;
        d.after_save();
        assert_eq!(d.snapshot().destination, None);
        d.commit(7, B, true);
        d.after_save();
        d.commit(9, A, false);
        assert_eq!(d.snapshot().loaded, Some(A));
        assert_eq!(d.snapshot().destination, Some(B));
        assert_eq!(d.snapshot().commit_seq, Some(7));
        assert_eq!(d.snapshot().generation, generation);
        read(&mut d, 10, t, B);
        d.commit(13, B, true);
        assert_eq!(d.before_load(14, t), None);
        assert_eq!(d.snapshot().commit_seq, Some(13));
        start(&mut d, 15, t, B);
        d.after_save();
        d.after_load(Some(18), t);
        assert_eq!(d.snapshot().loaded, None);
    }

    #[test]
    fn empty_or_duplicate_blobs_are_ambiguous() {
        let h = ("Save Game Header".to_owned(), vec![1]);
        let data = ("Save Game Data".to_owned(), vec![2]);
        for blobs in [
            vec![(h.0.clone(), vec![])],
            vec![h.clone(), (data.0.clone(), vec![])],
            vec![h.clone(), h.clone()],
            vec![h.clone(), data.clone(), data.clone()],
        ] {
            assert!(Parts::classify(&blobs).other);
        }
    }

    #[test]
    fn intervening_return_breaks_complete_and_partial_read_bursts() {
        let now = Instant::now();
        for split in 1..=3 {
            let mut d = Detector::default();
            start(&mut d, 1, now, A);
            for (i, part) in [H, H, BOTH].into_iter().enumerate() {
                d.delivered(5 + i as u64, now, B, part);
                if i + 1 == split {
                    d.after_load(Some(4), now);
                }
            }
            assert_eq!(d.before_load(9, now), None);
        }
    }
}
