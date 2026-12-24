//! Validation-only evidence for tracing the phone's statement labels.
//! The same words can appear elsewhere. A lookup alone does not establish
//! that a specific transaction, screen or icon used the label.
use super::Entry;
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    time::Duration,
};

const NAMES: &[&str] = &[
    "BuckMe",
    "Checking Account",
    "View Transactions",
    "Transactions",
    "Unknown",
    "Vice Auto Customs",
    "Pay 'n' Spray",
    "Pay ’n’ Spray",
    "Yasmani",
    "Tyrone",
    "Zenon's Pawn Shop",
    "Zenon’s Pawn Shop",
    "Prestige Firearms",
];
const MAX_BYTES: usize = 24;
static ENABLED: AtomicBool = AtomicBool::new(false);
static DROPPED: AtomicU32 = AtomicU32::new(0);
static BATCH: Mutex<Batch> = Mutex::new(Batch([None; 32]));

fn opted_in(flag: Option<&str>, session: Option<&str>) -> bool {
    flag == Some("1")
        && session.is_some_and(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()))
}

pub(super) fn requested() -> bool {
    if !opted_in(
        std::env::var("VICKIMOD_MERCHANT_TRACE").ok().as_deref(),
        std::env::var("VICKIMOD_PLAYGROUND_SESSION").ok().as_deref(),
    ) {
        return false;
    }
    let Ok(exe) = std::env::current_exe().and_then(|p| p.canonicalize()) else {
        return false;
    };
    let Some(root) = exe.parent().and_then(|p| p.parent()) else {
        return false;
    };
    let profile = root.join("validation-7d");
    [
        ("LARP_MODS_DIR", "mods"),
        ("LARP_DATA_DIR", "data"),
        ("VICKI_VALIDATION_MODS_DIR", "mods"),
        ("VICKI_VALIDATION_DATA_DIR", "data"),
    ]
    .iter()
    .all(|(key, dir)| {
        std::env::var_os(key).is_some_and(|p| {
            PathBuf::from(p)
                .canonicalize()
                .is_ok_and(|p| p == profile.join(dir))
        })
    })
}

#[derive(Clone, Copy)]
struct Hit {
    key: u32,
    name: &'static str,
    count: u32,
}

#[derive(Default)]
struct Batch([Option<Hit>; 32]);

impl Batch {
    fn record(&mut self, key: u32, name: &'static str) -> bool {
        for slot in &mut self.0 {
            match slot {
                Some(hit) if hit.key == key && hit.name == name => {
                    hit.count = hit.count.saturating_add(1);
                    return true;
                }
                None => {
                    *slot = Some(Hit {
                        key,
                        name,
                        count: 1,
                    });
                    return true;
                }
                _ => {}
            }
        }
        false
    }
}

/// The caller lends the title's lookup result while its text lock is held.
unsafe fn classify(stock: *const Entry, plain: usize) -> Option<&'static str> {
    // SAFETY: inspect just the vtable before assuming a plain entry layout.
    if stock.is_null() || unsafe { stock.cast::<usize>().read_unaligned() } != plain {
        return None;
    }
    // SAFETY: the verified getter reads a C string pointer from the next word.
    let p = unsafe { (&raw const (*stock).words).read_unaligned() } as *const u8;
    if p.is_null() {
        return None;
    }
    for len in 0..=MAX_BYTES {
        // SAFETY: never read past the first NUL, including short strings.
        if unsafe { *p.add(len) } == 0 {
            let words = unsafe { std::slice::from_raw_parts(p, len) };
            return NAMES
                .iter()
                .copied()
                .find(|name| name.as_bytes().eq_ignore_ascii_case(words));
        }
    }
    None
}

/// The caller lends the stock result only until the hook returns.
#[inline]
pub(super) unsafe fn observe(key: u32, stock: *const Entry, plain: usize) {
    if ENABLED.load(Relaxed)
        && let Some(name) = unsafe { classify(stock, plain) }
        && !BATCH.try_lock().is_ok_and(|mut b| b.record(key, name))
    {
        DROPPED.fetch_add(1, Relaxed);
    }
}

pub(super) fn start() {
    // Keep allocation, logging and waiting entirely off the lookup thread.
    let worker = std::thread::Builder::new()
        .name("merchant-labels".into())
        .spawn(|| {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let batch = std::mem::take(&mut *BATCH.lock().unwrap_or_else(|e| e.into_inner()));
                for hit in batch.0.into_iter().flatten() {
                    tracing::info!(
                        key = format_args!("{:#010x}", hit.key),
                        name = hit.name,
                        hits = hit.count,
                        "mods: merchant stock label candidate"
                    );
                }
                let dropped = DROPPED.swap(0, Relaxed);
                if dropped > 0 {
                    tracing::warn!(dropped, "mods: merchant label trace incomplete");
                }
            }
        });
    match worker {
        Ok(_) => {
            ENABLED.store(true, Relaxed);
            tracing::info!("mods: merchant stock label trace ready");
        }
        Err(error) => tracing::warn!(%error, "mods: merchant label trace unavailable"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_opt_in_and_playground_session() {
        let session = Some("0123456789abcdef0123456789ABCDEF");
        assert!(opted_in(Some("1"), session));
        assert!(!opted_in(None, session));
        assert!(!opted_in(Some("0"), session));
        assert!(!opted_in(Some("1"), None));
        assert!(!opted_in(Some("1"), Some("1234")));
        assert!(!opted_in(
            Some("1"),
            Some("0123456789abcdef0123456789ABCDEz")
        ));
    }

    #[test]
    fn only_known_plain_whole_names_escape_the_hook() {
        let find = |words: &str| {
            let c = std::ffi::CString::new(words).unwrap();
            let entry = Entry {
                table: 7,
                words: c.as_ptr() as usize,
            };
            // SAFETY: both inputs outlive the call, only static names escape.
            unsafe { classify(&entry, 7) }
        };
        for &name in NAMES {
            assert_eq!(find(name), Some(name));
        }
        assert_eq!(find("TRANSACTIONS"), Some("Transactions"));
        for other in [
            "",
            "Unknown account",
            "Yasmani!",
            "Tyr",
            "Any unrecognized long text",
        ] {
            assert_eq!(find(other), None);
        }
        // SAFETY: neither a foreign table nor a null pointer can yield words.
        unsafe {
            assert_eq!(classify(std::ptr::null(), 7), None);
            assert_eq!(classify(&Entry { table: 9, words: 1 }, 7), None);
            assert_eq!(classify(&Entry { table: 7, words: 0 }, 7), None);
        }
    }

    #[test]
    fn keeps_aliases_separate_and_limits_each_batch() {
        let mut batch = Batch::default();
        assert!(batch.record(0, "Unknown"));
        for key in 0..31 {
            assert!(batch.record(key, "Yasmani"));
        }
        assert!(!batch.record(31, "Yasmani"));
        assert!(batch.record(0, "Yasmani"));
        assert_eq!(batch.0[0].unwrap().count, 1);
        assert_eq!(batch.0[1].unwrap().count, 2);
        assert_eq!(batch.0[2].unwrap().count, 1);
    }
}
