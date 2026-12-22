//! Observations only. A pattern of delivered reads and a nearby clock load
//! are evidence for diagnostics, never permission to select or write a save.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) struct Slot {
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
    pub fn classify<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        let mut parts = Self::default();
        for name in names {
            match name {
                "Save Game Header" => parts.header = true,
                "Save Game Data" => parts.data = true,
                _ => parts.other = true,
            }
        }
        parts
    }
}

struct Burst {
    start: Instant,
    slot: Slot,
    count: u8,
    data: bool,
}

#[derive(Default)]
pub(super) struct Detector {
    burst: Option<Burst>,
    candidate: Option<(u32, Instant)>,
}

impl Detector {
    // The reference session had three copies within 110 ms. Allow slower
    // machines some margin. The third row's sequence identifies this burst.
    pub fn delivered(
        &mut self,
        sequence: u32,
        now: Instant,
        slot: Slot,
        parts: Parts,
    ) -> (bool, bool) {
        if self
            .burst
            .as_ref()
            .is_none_or(|b| b.slot != slot || now.duration_since(b.start) > Duration::from_secs(1))
        {
            self.reset();
        }
        let b = self.burst.get_or_insert(Burst {
            start: now,
            slot,
            count: 0,
            data: false,
        });
        b.count = b.count.saturating_add(1);
        b.data |= parts.data;
        let triple = b.count == 3;
        let candidate = triple && b.data;
        if candidate {
            self.candidate = Some((sequence, now));
        }
        (triple, candidate)
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    // Consume once, even if the clock callback never returns. Never link
    // another clock operation to the same reads or to an expired candidate.
    pub fn before_load(&mut self, now: Instant) -> Option<u32> {
        let candidate = self.candidate;
        self.reset();
        candidate
            .filter(|(_, at)| now.duration_since(*at) <= Duration::from_secs(15))
            .map(|(sequence, _)| sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Slot = Slot {
        scope: 1,
        name: *b"SARC0015",
    };
    const DATA: Parts = Parts {
        header: false,
        data: true,
        other: false,
    };
    const HEADER: Parts = Parts {
        header: true,
        data: false,
        other: false,
    };

    #[test]
    fn triples_require_data_and_are_consumed_once_per_load() {
        let mut d = Detector::default();
        let now = Instant::now();
        for parts in [HEADER, Parts::classify(["unknown"].into_iter()), DATA, DATA] {
            assert_eq!(d.delivered(1, now, A, HEADER), (false, false));
            assert_eq!(d.delivered(2, now, A, parts), (false, false));
            assert_eq!(d.delivered(3, now, A, HEADER), (true, parts.data));
            assert_eq!(d.delivered(4, now, A, DATA), (false, false));
            assert_eq!(d.before_load(now), parts.data.then_some(3));
            assert_eq!(d.before_load(now), None);
        }
    }

    #[test]
    fn browsing_switching_profile_and_slow_copies_break_the_burst() {
        let mut d = Detector::default();
        let now = Instant::now();
        for (slot, delay) in [
            (
                Slot {
                    name: *b"SARC0002",
                    ..A
                },
                0,
            ),
            (Slot { scope: 2, ..A }, 0),
            (A, 1001),
        ] {
            d.delivered(1, now, A, DATA);
            d.delivered(2, now, A, DATA);
            let later = now + Duration::from_millis(delay);
            assert_eq!(d.delivered(3, later, slot, DATA), (false, false));
            assert_eq!(d.before_load(later), None);
        }
    }

    #[test]
    fn a_scan_or_commit_cancels_a_candidate_and_stale_reads_expire() {
        let now = Instant::now();
        let candidate = || {
            let mut d = Detector::default();
            for sequence in 1..=3 {
                d.delivered(sequence, now, A, DATA);
            }
            d
        };
        let mut d = candidate();
        d.reset();
        assert_eq!(d.before_load(now), None);
        let mut d = candidate();
        d.delivered(
            4,
            now,
            Slot {
                name: *b"SARC0000",
                ..A
            },
            HEADER,
        );
        assert_eq!(d.before_load(now), None);
        assert_eq!(
            candidate().before_load(now + Duration::from_secs(15)),
            Some(3)
        );
        assert_eq!(
            candidate().before_load(now + Duration::from_millis(15_001)),
            None
        );
    }
}
