//! Opt-in deferred GPU object retirement (`LARP_RETIRE_HOLD`).
//!
//! When explicitly enabled (`1`/`on`/`true`/`yes` → 16 submissions, or `2..=256`),
//! objects retired outside `Host::submit` are held past `finished` for extra
//! submissions (capped at 4096 objects / 128 MiB / 500 ms, flushed under memory
//! pressure) to guard against rare use-after-free GPU hangs.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

pub(crate) const HOLD_VAR: &str = "LARP_RETIRE_HOLD";
pub(crate) const HOLD_DEFAULT: u64 = 16;
pub(crate) const HOLD_MOST_SUBMISSIONS: u64 = 256;
pub(crate) const HOLD_MOST: usize = 4096;
pub(crate) const HOLD_MOST_BYTES: u64 = 128 << 20;
pub(crate) const HOLD_MOST_US: u64 = 500_000;

thread_local! {
    static OWN: Cell<u32> = const { Cell::new(0) };
    static DRAINING: Cell<bool> = const { Cell::new(false) };
}

pub(crate) struct OwnGuard;
impl Drop for OwnGuard {
    fn drop(&mut self) {
        OWN.with(|c| c.set(c.get().saturating_sub(1)));
    }
}

pub(crate) fn own_submission() -> OwnGuard {
    OWN.with(|c| c.set(c.get().saturating_add(1)));
    OwnGuard
}

pub(crate) struct OutsideGuard(u32);
impl Drop for OutsideGuard {
    fn drop(&mut self) {
        OWN.with(|c| c.set(self.0));
    }
}

pub(crate) fn outside_submission() -> OutsideGuard {
    let prev = OWN.with(|c| c.replace(0));
    OutsideGuard(prev)
}

#[inline]
pub(crate) fn in_own_submission() -> bool {
    OWN.with(|c| c.get() != 0)
}

pub(crate) struct DrainGuard(bool);
impl Drop for DrainGuard {
    fn drop(&mut self) {
        DRAINING.with(|c| c.set(self.0));
    }
}

pub(crate) fn enter_drain() -> DrainGuard {
    let prev = DRAINING.with(|c| c.replace(true));
    DrainGuard(prev)
}

#[inline]
pub(crate) fn draining() -> bool {
    DRAINING.with(|c| c.get())
}

pub(crate) fn hold_for(value: Option<&str>) -> u64 {
    let Some(raw) = value.map(str::trim).filter(|s| !s.is_empty()) else {
        return 0;
    };
    let lower = raw.to_ascii_lowercase();
    match lower.as_str() {
        "1" | "on" | "true" | "yes" => HOLD_DEFAULT,
        "0" | "off" | "false" | "no" => 0,
        _ => raw
            .parse::<u64>()
            .ok()
            .filter(|&n| (2..=HOLD_MOST_SUBMISSIONS).contains(&n))
            .unwrap_or(0),
    }
}

#[inline]
pub(crate) fn hold() -> u64 {
    static HOLD: OnceLock<u64> = OnceLock::new();
    *HOLD.get_or_init(|| {
        let n = hold_for(std::env::var(HOLD_VAR).ok().as_deref());
        if n > 0 {
            tracing::info!("{HOLD_VAR}={n}: holding retired GPU objects for {n} extra submissions");
        }
        n
    })
}

pub(crate) struct HoldEntry<T> {
    pub(crate) floor: u64,
    pub(crate) due: u64,
    pub(crate) at_us: u64,
    pub(crate) bytes: u64,
    pub(crate) object: T,
}

pub(crate) struct HoldQueue<T> {
    entries: VecDeque<HoldEntry<T>>,
    bytes: u64,
    pressed: AtomicBool,
}

impl<T> Default for HoldQueue<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> HoldQueue<T> {
    pub(crate) const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
            pressed: AtomicBool::new(false),
        }
    }

    pub(crate) fn push(&mut self, entry: HoldEntry<T>) {
        self.bytes = self.bytes.saturating_add(entry.bytes);
        self.entries.push_back(entry);
    }

    pub(crate) fn request_drain(&self) {
        self.pressed.store(true, Ordering::Release);
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Removes entries whose `floor <= finished` (never earlier than normal
    /// `retire`) once `due <= finished`, pressure is active, age >= `HOLD_MOST_US`,
    /// or count/byte caps are exceeded.
    pub(crate) fn take_ready(&mut self, finished: u64, now_us: u64) -> Vec<T> {
        let pressed = self.pressed.swap(false, Ordering::AcqRel);
        let mut ready = Vec::new();
        while let Some(front) = self.entries.front() {
            if front.floor > finished {
                break;
            }
            let due = front.due <= finished
                || pressed
                || now_us.saturating_sub(front.at_us) >= HOLD_MOST_US
                || self.entries.len() > HOLD_MOST
                || self.bytes > HOLD_MOST_BYTES;
            if !due {
                break;
            }
            if let Some(entry) = self.entries.pop_front() {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
                ready.push(entry.object);
            }
        }
        ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_for_parses_opt_in_values() {
        assert_eq!(hold_for(None), 0);
        assert_eq!(hold_for(Some("")), 0);
        assert_eq!(hold_for(Some("0")), 0);
        assert_eq!(hold_for(Some("off")), 0);
        assert_eq!(hold_for(Some("1")), HOLD_DEFAULT);
        assert_eq!(hold_for(Some("on")), HOLD_DEFAULT);
        assert_eq!(hold_for(Some("TRUE")), HOLD_DEFAULT);
        assert_eq!(hold_for(Some("yes")), HOLD_DEFAULT);
        assert_eq!(hold_for(Some("32")), 32);
        assert_eq!(hold_for(Some("256")), 256);
        assert_eq!(hold_for(Some("257")), 0);
    }

    #[test]
    fn hold_queue_never_releases_before_floor() {
        let mut q = HoldQueue::new();
        q.push(HoldEntry {
            floor: 10,
            due: 26,
            at_us: 0,
            bytes: HOLD_MOST_BYTES + 1,
            object: 1u32,
        });
        q.request_drain();
        assert!(q.take_ready(9, HOLD_MOST_US + 1).is_empty());
        assert_eq!(q.take_ready(10, 1), vec![1]);
        assert_eq!(q.len(), 0);
        assert_eq!(q.bytes(), 0);
    }

    #[test]
    fn hold_queue_releases_on_due_age_or_pressure() {
        let mut q = HoldQueue::new();
        q.push(HoldEntry { floor: 1, due: 17, at_us: 100, bytes: 8, object: "a" });
        q.push(HoldEntry { floor: 2, due: 18, at_us: 200, bytes: 8, object: "b" });
        assert!(q.take_ready(5, 500).is_empty());
        assert_eq!(q.take_ready(17, 500), vec!["a"]);
        assert_eq!(q.take_ready(17, 200 + HOLD_MOST_US), vec!["b"]);
        assert!(q.take_ready(17, 200 + HOLD_MOST_US).is_empty());
    }

    #[test]
    fn own_and_outside_submission_guards_nest_cleanly() {
        assert!(!in_own_submission());
        {
            let _own = own_submission();
            assert!(in_own_submission());
            {
                let _out = outside_submission();
                assert!(!in_own_submission());
            }
            assert!(in_own_submission());
        }
        assert!(!in_own_submission());
    }
}
