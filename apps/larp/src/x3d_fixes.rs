//! Three title-side crash guards ported from PengVIn `x3d_fixes.rs` (#1 `job_contexts`
//! is omitted because `batch_contexts.rs` already owns `0x50C_EF40`):
//! - #2 `fw_pool_guard` (`+0x524_7960`): serializes the 8-worker `fwPool` load phase with a
//!   recursive Windows `CRITICAL_SECTION` (spin count 4000).
//! - #3 `interior_pool_aabb` (`+0x50E_7329`): returns an inverted empty AABB on null bounds.
//! - #4 `global_cbuf_upload` (`+0x4E3_10F0`): skips early upload before ring pool 1 init.
//! Default ON; set `LARP_X3D_FIXES=0` or `off` to disable.

use std::cell::UnsafeCell;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

fn enabled() -> bool {
    !std::env::var("LARP_X3D_FIXES").is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

pub unsafe fn install(base: usize, size: usize) {
    if !enabled() {
        tracing::info!("x3d_fixes: disabled (LARP_X3D_FIXES=0)");
        return;
    }
    unsafe {
        fw_pool_guard::install(base, size);
        interior_pool_aabb::install(base, size);
        global_cbuf_upload::install(base, size);
    }
}

pub mod fw_pool_guard {
    use super::*;

    pub const FWPOOL_RVA: usize = 0x524_7960;
    pub const FWPOOL_PROLOGUE: [u8; 16] = [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC,
        0x48,
    ];

    // Win64 `CRITICAL_SECTION` is 40 bytes, 8-byte aligned.
    #[repr(C, align(8))]
    struct CriticalSection([u8; 40]);

    unsafe extern "system" {
        fn InitializeCriticalSectionAndSpinCount(cs: *mut CriticalSection, spin: u32) -> i32;
        fn TryEnterCriticalSection(cs: *mut CriticalSection) -> i32;
        fn EnterCriticalSection(cs: *mut CriticalSection);
        fn LeaveCriticalSection(cs: *mut CriticalSection);
    }

    struct SyncCs(UnsafeCell<CriticalSection>);
    unsafe impl Send for SyncCs {}
    unsafe impl Sync for SyncCs {}

    static FWPOOL_CS: SyncCs = SyncCs(UnsafeCell::new(CriticalSection([0u8; 40])));
    static FWPOOL_CS_INIT: Once = Once::new();
    static FWPOOL_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
    static FWPOOL_CALLS: AtomicU64 = AtomicU64::new(0);
    static FWPOOL_WAITS: AtomicU64 = AtomicU64::new(0);

    fn cs() -> *mut CriticalSection {
        FWPOOL_CS_INIT.call_once(|| unsafe {
            InitializeCriticalSectionAndSpinCount(FWPOOL_CS.0.get(), 4000);
        });
        FWPOOL_CS.0.get()
    }

    struct LeaveGuard(*mut CriticalSection);
    impl Drop for LeaveGuard {
        fn drop(&mut self) {
            unsafe { LeaveCriticalSection(self.0) };
        }
    }

    extern "system" fn guarded_fw_pool_worker(slot_idx: u32) {
        let lock = cs();
        unsafe {
            if TryEnterCriticalSection(lock) == 0 {
                FWPOOL_WAITS.fetch_add(1, Ordering::Relaxed);
                EnterCriticalSection(lock);
            }
        }
        let _leave = LeaveGuard(lock);
        FWPOOL_CALLS.fetch_add(1, Ordering::Relaxed);
        let orig: extern "system" fn(u32) =
            unsafe { std::mem::transmute(FWPOOL_ORIGINAL.load(Ordering::Acquire)) };
        orig(slot_idx);
    }

    pub(super) unsafe fn install(base: usize, size: usize) {
        if FWPOOL_RVA.checked_add(FWPOOL_PROLOGUE.len()).is_none_or(|end| end > size) {
            return;
        }
        let target = base + FWPOOL_RVA;
        let found = unsafe { std::slice::from_raw_parts(target as *const u8, FWPOOL_PROLOGUE.len()) };
        if found != FWPOOL_PROLOGUE {
            tracing::debug!("fwPool guard: prologue bytes differ, skipped");
            return;
        }
        let _ = cs();
        match unsafe {
            larp_loader::detour(
                target,
                &FWPOOL_PROLOGUE,
                &[],
                guarded_fw_pool_worker as *const () as usize,
                &FWPOOL_ORIGINAL,
            )
        } {
            Ok(()) => tracing::info!("fwPool guard: serialized 8-worker load phase (LARP_X3D_FIXES)"),
            Err(e) => tracing::warn!(error = %e, "fwPool guard: not placed"),
        }
    }
}

pub mod interior_pool_aabb {
    use super::*;

    pub const CALL_RVA: usize = 0x50E_7329;
    pub const CALL_BYTES: [u8; 5] = [0xE8, 0xE2, 0x02, 0x00, 0x00];
    pub const CONTEXT_RVA: usize = 0x50E_7321;
    pub const CONTEXT_BYTES: [u8; 41] = [
        0x4A, 0x8B, 0x8C, 0x2B, 0x88, 0x01, 0x00, 0x00, 0xE8, 0xE2, 0x02, 0x00, 0x00, 0xC5, 0xF8,
        0x28, 0x08, 0xC5, 0xF8, 0x28, 0x50, 0x10, 0xC5, 0xF0, 0xC2, 0xC2, 0x02, 0xC5, 0xF8, 0x50,
        0xC0, 0xF6, 0xD0, 0xA8, 0x07, 0x0F, 0x85, 0x9C, 0x00, 0x00, 0x00,
    ];
    pub const CALLEE_RVA: usize = 0x50E_7610;
    pub const CALLEE_BYTES: [u8; 5] = [0x48, 0x8D, 0x41, 0x70, 0xC3];
    pub const AABB_OFFSET: usize = 0x70;

    #[repr(C, align(16))]
    pub(super) struct EmptyAabb {
        pub(super) min: [f32; 4],
        pub(super) max: [f32; 4],
    }

    static EMPTY_AABB: EmptyAabb = EmptyAabb {
        min: [1.0, 1.0, 1.0, 0.0],
        max: [-1.0, -1.0, -1.0, 0.0],
    };

    pub(super) static NULL_SKIPPED: AtomicU64 = AtomicU64::new(0);

    #[cold]
    #[inline(never)]
    fn null_fallback() -> usize {
        let skipped = NULL_SKIPPED.fetch_add(1, Ordering::Relaxed) + 1;
        if skipped == 1 || skipped.is_power_of_two() {
            tracing::info!(skipped, "interior pool AABB: skipped null bounds pointer");
        }
        (&raw const EMPTY_AABB) as usize
    }

    pub extern "system" fn guarded(obj: usize) -> usize {
        if obj != 0 {
            return obj + AABB_OFFSET;
        }
        null_fallback()
    }

    pub(super) unsafe fn install(base: usize, size: usize) {
        let in_image = |rva: usize, len: usize| rva.checked_add(len).is_some_and(|end| end <= size);
        if !in_image(CONTEXT_RVA, CONTEXT_BYTES.len())
            || !in_image(CALLEE_RVA, CALLEE_BYTES.len())
            || !in_image(CALL_RVA, CALL_BYTES.len())
        {
            return;
        }
        let (context_ok, callee_ok) = unsafe {
            (
                std::slice::from_raw_parts((base + CONTEXT_RVA) as *const u8, CONTEXT_BYTES.len())
                    == CONTEXT_BYTES,
                std::slice::from_raw_parts((base + CALLEE_RVA) as *const u8, CALLEE_BYTES.len())
                    == CALLEE_BYTES,
            )
        };
        if !context_ok || !callee_ok {
            tracing::debug!("interior pool AABB guard: bytes differ, skipped");
            return;
        }
        match unsafe {
            larp_loader::call_site(base + CALL_RVA, &CALL_BYTES, guarded as *const () as usize)
        } {
            Ok(()) => tracing::info!("interior pool AABB guard: placed (LARP_X3D_FIXES)"),
            Err(e) => tracing::warn!(error = %e, "interior pool AABB guard: not placed"),
        }
    }
}

pub mod global_cbuf_upload {
    use super::*;

    pub const UPLOAD_RVA: usize = 0x4E3_10F0;
    pub const UPLOAD_PROLOGUE: [u8; 10] = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x70];
    pub const RING1_BASE_RVA: usize = 0x77A_E318;
    pub const RING1_STATE_RVA: usize = 0x77A_E348;

    static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
    static RING1_BASE: AtomicUsize = AtomicUsize::new(0);
    static RING1_STATE: AtomicUsize = AtomicUsize::new(0);
    static READY: AtomicBool = AtomicBool::new(false);
    pub(super) static SKIPPED: AtomicU64 = AtomicU64::new(0);

    #[inline]
    pub fn should_skip(table: u64, buf: u64, ring1_base: u64, ring1_state: u64) -> bool {
        table != 0 && buf == 0 && (ring1_base == 0 || ring1_state == 0)
    }

    extern "system" fn guarded(ctx: u64, table: u64, buf: u64) -> u64 {
        let original: extern "system" fn(u64, u64, u64) -> u64 =
            unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
        if table == 0 || buf != 0 || READY.load(Ordering::Acquire) {
            return original(ctx, table, buf);
        }
        let base_addr = RING1_BASE.load(Ordering::Relaxed);
        let state_addr = RING1_STATE.load(Ordering::Relaxed);
        let ring1_base = unsafe { (base_addr as *const u64).read_volatile() };
        std::sync::atomic::fence(Ordering::Acquire);
        let ring1_state = unsafe { (state_addr as *const u64).read_volatile() };
        if should_skip(table, buf, ring1_base, ring1_state) {
            let skipped = SKIPPED.fetch_add(1, Ordering::Relaxed) + 1;
            if skipped.is_power_of_two() {
                tracing::info!(skipped, "global cbuf upload guard: skipped early upload before ring1 init");
            }
            return 0;
        }
        READY.store(true, Ordering::Release);
        original(ctx, table, buf)
    }

    pub(super) unsafe fn install(base: usize, size: usize) {
        let in_image = |rva: usize, len: usize| rva.checked_add(len).is_some_and(|end| end <= size);
        if !in_image(UPLOAD_RVA, UPLOAD_PROLOGUE.len())
            || !in_image(RING1_BASE_RVA, 8)
            || !in_image(RING1_STATE_RVA, 8)
        {
            return;
        }
        let target = base + UPLOAD_RVA;
        let found = unsafe { std::slice::from_raw_parts(target as *const u8, UPLOAD_PROLOGUE.len()) };
        if found != UPLOAD_PROLOGUE {
            tracing::debug!("global cbuf upload guard: prologue bytes differ, skipped");
            return;
        }
        RING1_BASE.store(base + RING1_BASE_RVA, Ordering::Relaxed);
        RING1_STATE.store(base + RING1_STATE_RVA, Ordering::Relaxed);
        READY.store(false, Ordering::Relaxed);
        match unsafe {
            larp_loader::detour(target, &UPLOAD_PROLOGUE, &[], guarded as *const () as usize, &ORIGINAL)
        } {
            Ok(()) => tracing::info!("global cbuf upload guard: placed (LARP_X3D_FIXES)"),
            Err(e) => tracing::warn!(error = %e, "global cbuf upload guard: not placed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interior_pool_aabb_returns_offset_or_inverted_empty() {
        assert_eq!(interior_pool_aabb::guarded(0x1000), 0x1070);
        let empty = interior_pool_aabb::guarded(0) as *const interior_pool_aabb::EmptyAabb;
        let empty = unsafe { &*empty };
        assert!(empty.min[0] > empty.max[0]);
    }

    #[test]
    fn global_cbuf_upload_skips_only_when_ring1_uninitialized() {
        assert!(global_cbuf_upload::should_skip(1, 0, 0, 0));
        assert!(global_cbuf_upload::should_skip(1, 0, 0x1000, 0));
        assert!(global_cbuf_upload::should_skip(1, 0, 0, 1));
        assert!(!global_cbuf_upload::should_skip(1, 0, 0x1000, 1));
        assert!(!global_cbuf_upload::should_skip(0, 0, 0, 0));
        assert!(!global_cbuf_upload::should_skip(1, 0x2000, 0, 0));
    }
}
