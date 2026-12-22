//! Lightweight device-removed hang forensics rings:
//! - `LIST_RING`: last 256 submitted command lists (non-blocking `try_lock`).
//! - `RETIRE_RING`: last 1024 retired resource events (lock-free atomics).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

const LIST_RING_LEN: usize = 256;
const RETIRE_RING_LEN: usize = 1024;
const PIPELINE_NAMES: usize = 6;

struct ListEntry {
    seq: u64,
    us: u64,
    tid: u64,
    list_id: u64,
    compute: bool,
    pipelines: [Option<String>; PIPELINE_NAMES],
}

static LIST_RING: Mutex<(usize, Vec<ListEntry>)> = Mutex::new((0, Vec::new()));
static RETIRE_SEQ: AtomicU64 = AtomicU64::new(0);
// Each slot stores: [seq, us, tid, name_lo, name_hi]
static RETIRE_RING: [[AtomicU64; 5]; RETIRE_RING_LEN] =
    [const { [const { AtomicU64::new(0) }; 5] }; RETIRE_RING_LEN];

fn pack_name(name: &str) -> (u64, u64) {
    let mut bytes = [0u8; 16];
    let n = name.len().min(16);
    bytes[..n].copy_from_slice(&name.as_bytes()[..n]);
    let lo = u64::from_le_bytes(bytes[..8].try_into().unwrap());
    let hi = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    (lo, hi)
}

fn unpack_name(lo: u64, hi: u64) -> String {
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&lo.to_le_bytes());
    bytes[8..16].copy_from_slice(&hi.to_le_bytes());
    let len = bytes.iter().position(|&b| b == 0).unwrap_or(16);
    String::from_utf8_lossy(&bytes[..len]).into_owned()
}

pub(crate) fn note_retired(name: &str, us: u64, tid: u64) {
    let seq = RETIRE_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let slot = &RETIRE_RING[(seq as usize) % RETIRE_RING_LEN];
    let (lo, hi) = pack_name(name);
    slot[1].store(us, Ordering::Relaxed);
    slot[2].store(tid, Ordering::Relaxed);
    slot[3].store(lo, Ordering::Relaxed);
    slot[4].store(hi, Ordering::Relaxed);
    slot[0].store(seq, Ordering::Release);
}

pub(crate) fn note_list(seq: u64, us: u64, tid: u64, list_id: u64, compute: bool, mut names: Vec<String>) {
    let Ok(mut guard) = LIST_RING.try_lock() else {
        return;
    };
    let mut pipelines: [Option<String>; PIPELINE_NAMES] = Default::default();
    let start = names.len().saturating_sub(PIPELINE_NAMES);
    for (dst, name) in pipelines.iter_mut().zip(names.drain(start..)) {
        *dst = Some(name);
    }
    let entry = ListEntry { seq, us, tid, list_id, compute, pipelines };
    if guard.1.len() < LIST_RING_LEN {
        guard.1.push(entry);
    } else {
        let idx = guard.0 % LIST_RING_LEN;
        guard.1[idx] = entry;
    }
    guard.0 = guard.0.wrapping_add(1);
}

pub(crate) fn removal_text() -> String {
    let mut out = String::new();
    let mut retired: Vec<(u64, u64, u64, String)> = Vec::new();
    for slot in &RETIRE_RING {
        let seq = slot[0].load(Ordering::Acquire);
        if seq == 0 {
            continue;
        }
        let us = slot[1].load(Ordering::Relaxed);
        let tid = slot[2].load(Ordering::Relaxed);
        let name = unpack_name(
            slot[3].load(Ordering::Relaxed),
            slot[4].load(Ordering::Relaxed),
        );
        retired.push((seq, us, tid, name));
    }
    retired.sort_by_key(|r| r.0);
    if !retired.is_empty() {
        out.push_str("recent retirements (last 16):\n");
        let start = retired.len().saturating_sub(16);
        for (seq, us, tid, name) in &retired[start..] {
            out.push_str(&format!("  #{seq} t={us}us tid={tid} {name}\n"));
        }
    }
    if let Ok(guard) = LIST_RING.try_lock()
        && !guard.1.is_empty()
    {
        let mut lists: Vec<&ListEntry> = guard.1.iter().collect();
        lists.sort_by_key(|e| e.seq);
        let start = lists.len().saturating_sub(16);
        out.push_str("recent submitted lists (last 16):\n");
        for e in &lists[start..] {
            let kind = if e.compute { "cs" } else { "gfx" };
            out.push_str(&format!(
                "  #{seq} t={us}us tid={tid} list={id} {kind}",
                seq = e.seq,
                us = e.us,
                tid = e.tid,
                id = e.list_id
            ));
            for p in e.pipelines.iter().flatten() {
                out.push(' ');
                out.push_str(p);
            }
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_unpack_roundtrips_and_truncates() {
        let (lo, hi) = pack_name("TexHeap");
        assert_eq!(unpack_name(lo, hi), "TexHeap");
        let (lo2, hi2) = pack_name("0123456789abcdef_extra");
        assert_eq!(unpack_name(lo2, hi2), "0123456789abcdef");
    }

    #[test]
    fn note_retired_and_list_appear_in_removal_text() {
        note_retired("test-res", 42, 7);
        note_list(99, 100, 7, 123, false, vec!["pso_a".into(), "pso_b".into()]);
        let text = removal_text();
        assert!(text.contains("test-res"));
        assert!(text.contains("pso_a"));
        assert!(text.contains("pso_b"));
    }
}
