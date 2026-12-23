//! Prevents the ~0.5-stop exposure snap when opening or closing the phone by
//! preserving the exposure-reset counter around the phone timecycle modifier
//! (`0x89fc4a95`). Ported from PengVIn.
//! Default ON; set `LARP_PHONE_EXPOSURE_FIX=0` or `off` to disable.

use std::sync::atomic::Ordering::{Acquire, Relaxed};
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicUsize};

const SET: usize = 0x3c2_3680;
const SET_HEAD: [u8; 6] = [0x48, 0x83, 0xec, 0x28, 0x89, 0xca];
const CLEAR: usize = 0x3c3_5f40;
const CLEAR_HEAD: [u8; 10] = [0x48, 0xb8, 0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x80, 0x3f];
const COUNTER: usize = 0x765_9800;
const SCRIPT_MODIFIER: usize = 0xab4_bb04;
const REQUEST: u32 = 3;
const PHONE: u32 = 0x89fc_4a95;

static ORIG_SET: AtomicUsize = AtomicUsize::new(0);
static ORIG_CLEAR: AtomicUsize = AtomicUsize::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);
static PHONE_INDEX: AtomicI32 = AtomicI32::new(-1);

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

fn keep_counter(counter: &AtomicU32, phone: bool, call: impl FnOnce()) {
    let before = counter.load(Relaxed);
    call();
    if phone {
        let _ = counter.compare_exchange(REQUEST, before, Relaxed, Relaxed);
    }
}

fn is_phone(current: i32, phone: i32) -> bool {
    current >= 0 && current == phone
}

fn counter(base: usize) -> &'static AtomicU32 {
    unsafe { AtomicU32::from_ptr((base + COUNTER) as *mut u32) }
}

fn script_modifier(base: usize) -> i32 {
    unsafe { ((base + SCRIPT_MODIFIER) as *const i32).read_volatile() }
}

unsafe extern "system" fn set(hash: u32) -> u64 {
    let title = unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(u32) -> u64>(ORIG_SET.load(Acquire))
    };
    let base = BASE.load(Relaxed);
    let mut made = 0;
    keep_counter(counter(base), hash == PHONE, || {
        made = unsafe { title(hash) };
    });
    if hash == PHONE {
        PHONE_INDEX.store(script_modifier(base), Relaxed);
    }
    made
}

unsafe extern "system" fn clear() -> u64 {
    let title = unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn() -> u64>(ORIG_CLEAR.load(Acquire))
    };
    let base = BASE.load(Relaxed);
    let phone = is_phone(script_modifier(base), PHONE_INDEX.load(Relaxed));
    let mut made = 0;
    keep_counter(counter(base), phone, || made = unsafe { title() });
    made
}

fn enabled() -> bool {
    !std::env::var("LARP_PHONE_EXPOSURE_FIX").is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

pub unsafe fn install(base: usize, size: usize) {
    if !enabled() {
        tracing::info!("title patch: phone exposure fix disabled (LARP_PHONE_EXPOSURE_FIX=0)");
        return;
    }
    let regions = [
        (SET, 0x30, 0x2ed4_31b6_379c_cea2),
        (CLEAR, 0x2c, 0xac2b_57c5_5cde_c7c1),
        (0x5b7_d8f0, 7, 0x6479_7bed_5051_5227),
        (0x555_30a0, 0x1a5, 0x9e59_3af1_0098_09ac),
    ];
    for (at, len, hash) in regions {
        if at + len > size
            || fnv(unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) }) != hash
        {
            tracing::debug!("phone exposure: another title build, skipped");
            return;
        }
    }
    BASE.store(base, Relaxed);
    let hooks: [(usize, &[u8], usize, &AtomicUsize); 2] = [
        (SET, &SET_HEAD, set as *const () as usize, &ORIG_SET),
        (CLEAR, &CLEAR_HEAD, clear as *const () as usize, &ORIG_CLEAR),
    ];
    for (at, head, hook, original) in hooks {
        if let Err(error) = unsafe { larp_loader::detour(base + at, head, &[], hook, original) } {
            tracing::warn!(%error, "phone exposure: not hooked");
            return;
        }
    }
    tracing::info!("phone exposure: phone modifier preserves exposure easing (LARP_PHONE_EXPOSURE_FIX)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_s_request_gives_the_counter_back_what_it_held() {
        for (name, phone, before, after, want) in [
            ("nothing pending", true, 0, REQUEST, 0),
            ("a cut's reset pending", true, 2, REQUEST, 2),
            ("another modifier", false, 0, REQUEST, REQUEST),
            ("a frame counted it down", true, 0, 2, 2),
        ] {
            let counter = AtomicU32::new(before);
            keep_counter(&counter, phone, || counter.store(after, Relaxed));
            assert_eq!(counter.load(Relaxed), want, "{name}");
        }
    }

    #[test]
    fn only_the_phone_s_modifier_set_is_the_phone_s() {
        assert!(is_phone(3553, 3553));
        assert!(!is_phone(63, 3553));
        assert!(!is_phone(-1, -1));
    }
}
