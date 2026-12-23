//! A polling interface to the same update sequence as game_events.
//! The scheduler guarantees one writer. No allocations or locks on updates.
use super::*;

pub(super) static TABLE: GameStateV1 = GameStateV1 {
    size: size_of::<GameStateV1>() as u32,
    abi_version: ABI_VERSION,
    read,
};

const SNAPSHOT_SIZE: u32 = size_of::<GameStateSnapshotV1>() as u32;
const GAP_US: u64 = 2_000_000;

pub(super) struct Clock {
    enabled: AtomicBool,
    start: Instant,
    sequence: AtomicU64,
    time_us: AtomicU64,
    interval_us: AtomicU64,
}

impl Clock {
    pub(super) fn new() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            start: Instant::now(),
            sequence: AtomicU64::new(0),
            time_us: AtomicU64::new(0),
            interval_us: AtomicU64::new(0),
        }
    }

    pub(super) fn enable(&self) {
        self.enabled.store(true, Release);
    }

    pub(super) fn record(&self, sequence: u64) {
        if self.enabled.load(Acquire) {
            self.publish(sequence, self.start.elapsed().as_micros() as u64);
        }
    }

    fn publish(&self, sequence: u64, now_us: u64) {
        // Zero marks the write in progress. All three atomics participate
        // in one total order, so equal nonzero bookends give a coherent read.
        let first = self.sequence.swap(0, SeqCst) == 0;
        let previous = self.time_us.swap(now_us, SeqCst);
        let interval = if first {
            GAP_US
        } else {
            now_us.saturating_sub(previous)
        };
        self.interval_us.store(interval, SeqCst);
        self.sequence.store(sequence, SeqCst);
    }

    fn snapshot(&self, now_us: impl Fn() -> u64) -> Result<GameStateSnapshotV1, i32> {
        // A concurrent update may invalidate a sample. Never wait on
        // another thread or hand out mixed values when this happens.
        for _ in 0..3 {
            let sequence = self.sequence.load(SeqCst);
            if sequence == 0 {
                continue;
            }
            let at = self.time_us.load(SeqCst);
            let interval = self.interval_us.load(SeqCst);
            let age = now_us().saturating_sub(at);
            if self.sequence.load(SeqCst) != sequence {
                continue;
            }
            let mut flags = 0;
            if age < GAP_US {
                flags |= STATE_FRESH;
                if interval < GAP_US {
                    flags |= STATE_INTERVAL;
                }
            }
            return Ok(GameStateSnapshotV1 {
                size: SNAPSHOT_SIZE,
                flags,
                sequence,
                age_ms: age / 1_000,
                interval_us: if flags & STATE_INTERVAL != 0 {
                    interval
                } else {
                    0
                },
            });
        }
        Err(UNAVAILABLE)
    }
}

unsafe extern "system" fn read(
    raw: *mut c_void,
    out: *mut GameStateSnapshotV1,
    capacity: u32,
) -> i32 {
    status(|| {
        if out.is_null() || !out.is_aligned() {
            return Err(INVALID);
        }
        if capacity < SNAPSHOT_SIZE {
            return Err(BUFFER_TOO_SMALL);
        }
        // SAFETY: the caller supplies a writable aligned v1 output and
        // returns the registered context under the host contract.
        unsafe { out.write(GameStateSnapshotV1::default()) };
        let plugin = unsafe { context(raw)? };
        let scheduler = SCHEDULER.get().ok_or(UNAVAILABLE)?;
        scheduler.index(plugin)?;
        let clock = &scheduler.state;
        let snapshot = clock.snapshot(|| clock.start.elapsed().as_micros() as u64)?;
        if scheduler.admission.load(Acquire) & CLOSED != 0 {
            return Err(UNAVAILABLE);
        }
        unsafe { out.write(snapshot) };
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_intervals_and_interleaved_publications() {
        let clock = Clock::new();
        clock.record(9);
        assert_eq!(clock.snapshot(|| 0), Err(UNAVAILABLE));
        clock.publish(10, 50);
        let first = clock.snapshot(|| 2_050).unwrap();
        assert_eq!(
            (first.sequence, first.age_ms, first.flags),
            (10, 2, STATE_FRESH)
        );
        clock.publish(11, 60);
        let next = clock.snapshot(|| 60).unwrap();
        assert_eq!(
            (next.flags, next.interval_us),
            (STATE_FRESH | STATE_INTERVAL, 10)
        );
        let stale = clock.snapshot(|| 60 + GAP_US).unwrap();
        assert_eq!(
            (stale.sequence, stale.age_ms, stale.flags, stale.interval_us),
            (11, 2000, 0, 0)
        );
        clock.publish(12, 60 + GAP_US);
        assert_eq!(clock.snapshot(|| 60 + GAP_US).unwrap().flags, STATE_FRESH);
        let change = std::cell::Cell::new(true);
        let coherent = clock
            .snapshot(|| {
                if change.replace(false) {
                    clock.publish(13, GAP_US + 92);
                }
                GAP_US + 93
            })
            .unwrap();
        assert_eq!((coherent.sequence, coherent.interval_us), (13, 32));
    }
}
