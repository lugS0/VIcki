//! Substitute existing plain labels by exact wording, or supply a namespaced
//! label after the title searches all requested tables and finds nothing.
//! See docs/asset-mods.md for the provider contract and reference.
use std::{
    collections::BTreeMap,
    ffi::{CString, c_void},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

mod labels;
mod merchant;

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
// Both direct and remapped label requests arrive here after the engine
// resolves the key. The caller still owns table selection and reporting.
const LOOKUP: usize = 0x375_8400;
const START: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x30,
];
const PLAIN_TABLE: usize = 0x650_1a20;
const GET_WORDS: usize = 0x375_6770;
const MAX_WORDS: usize = 4096;
const MAX_PAIRS: usize = 32_768;
const MAX_BYTES: usize = 8 << 20;

type Emit = unsafe extern "system" fn(*mut c_void, u32, *const u8, usize, *const u8, usize) -> bool;
type Query = unsafe extern "system" fn(*mut c_void, Emit) -> bool;
type Lookup = unsafe extern "system" fn(u32, *const u64, u32) -> *const Entry;
static PROVIDERS: Mutex<Vec<(String, Query)>> = Mutex::new(Vec::new());
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static OVERRIDES: OnceLock<Overrides> = OnceLock::new();

#[cfg(test)]
pub(super) fn provider_count() -> usize {
    PROVIDERS.lock().unwrap().len()
}

#[cfg(windows)]
pub(super) unsafe fn discover(module: *mut c_void, name: String) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }
    // SAFETY: the loader retains this native module for the entire process.
    let added = unsafe { GetProcAddress(module, c"vicki_labels_v1".as_ptr().cast()) };
    if !added.is_null() {
        // SAFETY: providers implementing this symbol use the additive label ABI.
        let query = unsafe { std::mem::transmute::<*mut c_void, labels::Query>(added) };
        labels::PROVIDERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((name.clone(), query));
    }
    let address = unsafe { GetProcAddress(module, c"vicki_text_v1".as_ptr().cast()) };
    if !address.is_null() {
        // SAFETY: this optional export promises the v1 calling convention.
        let query = unsafe { std::mem::transmute::<*mut c_void, Query>(address) };
        PROVIDERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((name, query));
    }
}

#[derive(Default)]
struct Batch {
    words: BTreeMap<(u32, String), String>,
    bytes: usize,
    invalid: bool,
}

impl Batch {
    fn add(&mut self, key: u32, old: &[u8], new: &[u8]) -> bool {
        let (Ok(old), Ok(new)) = (std::str::from_utf8(old), std::str::from_utf8(new)) else {
            return false;
        };
        if key == 0 || old.chars().any(char::is_control) || new.chars().any(char::is_control) {
            return false;
        }
        let id = (key, old.to_owned());
        if let Some(prior) = self.words.get(&id) {
            return prior == new;
        }
        let cost = old.len() + new.len();
        if self.words.len() >= MAX_PAIRS || self.bytes + cost > MAX_BYTES {
            return false;
        }
        self.bytes += cost;
        self.words.insert(id, new.to_owned());
        true
    }

    // Compare every alias before changing the existing catalog. Identical
    // mappings can occur in more than one locale or in two providers.
    fn merge(&mut self, mut next: Self) -> bool {
        if next.invalid {
            return false;
        }
        let mut cost = 0;
        for (id, value) in &next.words {
            if let Some(prior) = self.words.get(id) {
                if prior != value {
                    return false;
                }
            } else {
                cost += id.1.len() + value.len();
            }
        }
        next.words.retain(|id, _| !self.words.contains_key(id));
        if self.words.len() + next.words.len() > MAX_PAIRS || self.bytes + cost > MAX_BYTES {
            return false;
        }
        self.bytes += cost;
        self.words.append(&mut next.words);
        true
    }
}

unsafe extern "system" fn emit(
    ctx: *mut c_void,
    key: u32,
    old: *const u8,
    old_len: usize,
    new: *const u8,
    new_len: usize,
) -> bool {
    // SAFETY: synchronous provider returns the same context on the calling thread.
    let batch = unsafe { &mut *ctx.cast::<Batch>() };
    let valid = |p: *const u8, len| !p.is_null() && (1..=MAX_WORDS).contains(&len);
    if !valid(old, old_len) || !valid(new, new_len) {
        batch.invalid = true;
    } else if !batch.invalid {
        // SAFETY: trusted provider lends exactly these readable UTF-8 spans.
        batch.invalid = !unsafe {
            batch.add(
                key,
                std::slice::from_raw_parts(old, old_len),
                std::slice::from_raw_parts(new, new_len),
            )
        };
    }
    !batch.invalid
}

fn collect(providers: Vec<(String, Query)>) -> Batch {
    let mut all = Batch::default();
    for (name, query) in providers {
        let mut batch = Batch::default();
        // SAFETY: v1 emission completes before the provider returns.
        let offered = unsafe { query((&raw mut batch).cast(), emit) };
        let count = batch.words.len();
        if batch.invalid || (offered && !all.merge(batch)) {
            tracing::warn!(provider=%name, "mods: rejected invalid or conflicting text batch");
        } else if offered && count > 0 {
            tracing::info!(provider=%name, count, "mods: registered text provider");
        }
    }
    all
}

// Plain entries are two pointer-sized fields. The title's own getter
// reads the NUL-terminated word pointer from +8. No entry is mutated.
#[repr(C)]
struct Entry {
    table: usize,
    words: usize,
}

struct Replacement {
    entry: Entry,
    _owner: CString,
    reported: AtomicBool,
}

impl Replacement {
    fn new(plain: usize, words: CString) -> Self {
        Self {
            entry: Entry {
                table: plain,
                words: words.as_ptr() as usize,
            },
            _owner: words,
            reported: AtomicBool::new(false),
        }
    }
}

struct Overrides {
    plain: usize,
    by_key: BTreeMap<u32, BTreeMap<String, Replacement>>,
}

impl Overrides {
    fn new(batch: Batch, plain: usize) -> Self {
        let mut out = Self {
            plain,
            by_key: BTreeMap::new(),
        };
        for ((key, old), text) in batch.words {
            let words = CString::new(text).expect("control characters excluded by emit");
            out.by_key
                .entry(key)
                .or_default()
                .insert(old, Replacement::new(plain, words));
        }
        out
    }

    /// The lookup's caller holds the title's text lock. The stock entry
    /// and its C string stay valid only for this call. Never retain either.
    unsafe fn select(&self, key: u32, stock: *const Entry) -> Option<&Entry> {
        let variants = self.by_key.get(&key)?;
        // SAFETY: check the first word before reading any plain-entry field.
        if stock.is_null() || unsafe { stock.cast::<usize>().read_unaligned() } != self.plain {
            return None;
        }
        let p = unsafe { (&raw const (*stock).words).read_unaligned() } as *const u8;
        if p.is_null() {
            return None;
        }
        // A short C string can end at a page boundary. Read only through
        // its first NUL, with a hard cap also on unmatchable long strings.
        for len in 0..=MAX_WORDS {
            // SAFETY: each preceding byte was nonzero in the live C string.
            if unsafe { *p.add(len) } == 0 {
                let bytes = unsafe { std::slice::from_raw_parts(p, len) };
                let item = variants.get(std::str::from_utf8(bytes).ok()?)?;
                if !item.reported.load(Ordering::Relaxed)
                    && !item.reported.swap(true, Ordering::Relaxed)
                {
                    tracing::info!(
                        label = format_args!("{key:#010x}"),
                        "mods: plain text override matched"
                    );
                }
                return Some(&item.entry);
            }
        }
        None
    }
}

unsafe extern "system" fn lookup(count: u32, tables: *const u64, key: u32) -> *const Entry {
    // SAFETY: the loader publishes the trampoline before any lookup. The
    // engine passes a count and a borrowed array of 8-byte table handles.
    let original =
        unsafe { std::mem::transmute::<usize, Lookup>(ORIGINAL.load(Ordering::Acquire)) };
    let stock = unsafe { original(count, tables, key) };
    // The title returns null on a miss. A zero-table probe is not a search.
    if stock.is_null() && count > 0 && !tables.is_null() {
        return labels::fallback(key).map_or(stock, std::ptr::from_ref);
    }
    if let Some(labels) = OVERRIDES.get() {
        // SAFETY: stock remains borrowed under the title's text lock. Observe
        // only stock entries, before any provider can substitute the words.
        unsafe { merchant::observe(key, stock, labels.plain) };
        if let Some(entry) = unsafe { labels.select(key, stock) } {
            return entry;
        }
    }
    stock
}

/// # Safety
/// The loader has mapped and relocated this hash's image. No title thread is running.
pub(crate) unsafe fn install(hash: &str, base: usize) {
    let providers = std::mem::take(&mut *PROVIDERS.lock().unwrap_or_else(|e| e.into_inner()));
    let additions =
        std::mem::take(&mut *labels::PROVIDERS.lock().unwrap_or_else(|e| e.into_inner()));
    let trace = merchant::requested();
    if providers.is_empty() && additions.is_empty() && !trace {
        return;
    }
    if !hash.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("mods: no text adapter for this build");
        return;
    }
    let plain = base + PLAIN_TABLE;
    // SAFETY: the verified build has a relocated plain text vtable here.
    if unsafe { ((plain + 8) as *const usize).read() } != base + GET_WORDS {
        tracing::warn!("mods: plain text getter mismatch");
        return;
    }
    let batch = collect(providers);
    let count = batch.words.len();
    let entries = Overrides::new(batch, plain);
    let custom = labels::collect(additions, &entries);
    if (count == 0 && custom.is_empty() && !trace) || OVERRIDES.set(entries).is_err() {
        return;
    }
    // SAFETY: whole, position-independent pushes and stack adjustment from
    // this build. detour checks the bytes before writing any instructions.
    match unsafe {
        larp_loader::detour(
            base + LOOKUP,
            START,
            &[],
            lookup as *const () as usize,
            &ORIGINAL,
        )
    } {
        Ok(()) => {
            if count != 0 {
                tracing::info!(count, "mods: plain text overrides ready");
            }
            labels::publish(custom);
            if trace {
                merchant::start();
            }
        }
        Err(error) => tracing::warn!(%error, "mods: text lookup unavailable"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a trusted local text provider in an isolated profile"]
    fn local_text_provider() {
        let dll = std::path::PathBuf::from(std::env::var_os("VICKI_TEST_ASSET_DLL").unwrap());
        crate::mods::load_library(&dll, &mut Vec::new()).unwrap();
        let providers = std::mem::take(&mut *PROVIDERS.lock().unwrap());
        let batch = collect(providers);
        let expected = std::env::var("VICKI_TEST_LABEL_COUNT")
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert!(expected > 0);
        assert_eq!(batch.words.len(), expected);
        let entries = Overrides::new(batch, 123);
        for (&key, variants) in &entries.by_key {
            for (old, mapping) in variants {
                let c = CString::new(old.as_str()).unwrap();
                let stock = Entry {
                    table: 123,
                    words: c.as_ptr() as usize,
                };
                // SAFETY: the entry and C string stay live for this call.
                let entry = unsafe { entries.select(key, &stock) }.unwrap();
                assert_eq!(entry.words, mapping._owner.as_ptr() as usize);
                assert_ne!(mapping._owner.as_bytes(), c.as_bytes());
            }
        }
        println!("Verified {expected} text callbacks");
        if let Some(cases) = std::env::var_os("VICKI_TEST_TEXT_CASES") {
            let cases = std::fs::read_to_string(cases).unwrap();
            for line in cases.lines() {
                let mut row = line.splitn(3, '\t');
                let key = u32::from_str_radix(row.next().unwrap(), 16).unwrap();
                let old = CString::new(row.next().unwrap()).unwrap();
                let expected = row.next().unwrap();
                let stock = Entry {
                    table: 123,
                    words: old.as_ptr() as usize,
                };
                // SAFETY: the stock words live through this lookup, and
                // any replacement is owned by the still-live catalog.
                let entry = unsafe { entries.select(key, &stock) }.unwrap_or(&stock);
                let actual = unsafe { std::ffi::CStr::from_ptr(entry.words as *const _) };
                assert_eq!(actual.to_bytes(), expected.as_bytes(), "label {key:#010x}");
            }
            println!("Verified {} expected label results", cases.lines().count());
        }
    }

    unsafe extern "system" fn first(ctx: *mut c_void, f: Emit) -> bool {
        unsafe {
            f(ctx, 7, b"Car".as_ptr(), 3, b"Auto".as_ptr(), 4)
                && f(ctx, 7, b"Car".as_ptr(), 3, b"Auto".as_ptr(), 4)
                && f(ctx, 7, b"Coche".as_ptr(), 5, "Rubí".as_ptr(), 5)
        }
    }

    unsafe extern "system" fn conflict(ctx: *mut c_void, f: Emit) -> bool {
        unsafe {
            f(ctx, 8, b"More".as_ptr(), 4, b"New".as_ptr(), 3)
                && f(ctx, 7, b"Car".as_ptr(), 3, b"Other".as_ptr(), 5)
        }
    }

    #[test]
    fn aliases_are_exact_and_provider_conflicts_are_atomic() {
        let batch = collect(vec![("first".into(), first), ("conflict".into(), conflict)]);
        assert_eq!(batch.words.len(), 2);
        assert_eq!(batch.bytes, 17);
        let table = Overrides::new(batch, 12);
        let find = |key, kind, text: &std::ffi::CStr| {
            let e = Entry {
                table: kind,
                words: text.as_ptr() as usize,
            };
            unsafe { table.select(key, &e) }.map(|r| r.words)
        };
        let p = find(7, 12, c"Coche").unwrap();
        assert_eq!(
            unsafe { std::ffi::CStr::from_ptr(p as *const _) }
                .to_str()
                .unwrap(),
            "Rubí"
        );
        assert_eq!(find(7, 12, c"Coche"), Some(p));
        assert_eq!(find(7, 12, c"Cars"), None);
        assert_eq!(find(7, 12, c"Ca"), None);
        assert_eq!(find(7, 12, c"car"), None);
        assert_eq!(find(8, 12, c"More"), None);
        assert_eq!(find(7, 13, c"Car"), None);
        assert_eq!(find(8, 12, c"Car"), None);
        assert!(unsafe { table.select(7, std::ptr::null()) }.is_none());
        let long = CString::new(vec![b'A'; MAX_WORDS + 1]).unwrap();
        assert_eq!(find(7, 12, &long), None);
    }

    #[test]
    fn malformed_aliases_reject_the_batch() {
        for bad in [
            b"".as_slice(),
            b"NUL\0",
            b"\xff",
            b"\n",
            &[b'x'; MAX_WORDS + 1],
        ] {
            let mut b = Batch::default();
            let ctx = (&raw mut b).cast();
            unsafe {
                assert!(!emit(ctx, 1, b"a".as_ptr(), 1, bad.as_ptr(), bad.len()));
                assert!(!emit(ctx, 2, b"a".as_ptr(), 1, b"b".as_ptr(), 1));
            }
            assert!(!Batch::default().merge(b));
        }
        let mut b = Batch::default();
        assert!(!b.add(0, b"a", b"b"));
        assert!(b.add(1, b"a", b"b"));
        assert!(!b.add(1, b"a", b"c"));
    }

    #[test]
    fn resolved_lookup_preserves_table_search_and_matches_both_label_routes() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn original(
            count: u32,
            tables: *const u64,
            key: u32,
        ) -> *const Entry {
            CALLS.fetch_add(1, Ordering::Relaxed);
            // SAFETY: the test passes two live table handles.
            if count != 2
                || tables.is_null()
                || unsafe { *tables.add(1) } != 202
                || key == 9
                || (key == 0x20b8c4ee && unsafe { *tables } == 101)
            {
                return std::ptr::null();
            }
            static STOCK: OnceLock<Entry> = OnceLock::new();
            STOCK.get_or_init(|| Entry {
                table: 12,
                words: c"Car".as_ptr() as usize,
            })
        }
        ORIGINAL.store(original as *const () as usize, Ordering::Release);
        let batch = collect(vec![("provider".into(), first)]);
        assert!(OVERRIDES.set(Overrides::new(batch, 12)).is_ok());
        let tables = [101u64, 202];
        // At this boundary the third argument is the resolved key. A
        // different key with identical words must still return stock.
        for (i, (key, expected)) in [(7, c"Auto"), (8, c"Car")].into_iter().enumerate() {
            let result = unsafe { lookup(2, tables.as_ptr(), key) };
            assert_eq!(CALLS.load(Ordering::Relaxed), i + 1);
            assert!(!result.is_null());
            assert_eq!(
                unsafe { std::ffi::CStr::from_ptr((*result).words as *const _) },
                expected
            );
        }
        labels::verify_reader(OVERRIDES.get().unwrap());
        let key = 0x20b8c4ee;
        assert!(unsafe { lookup(0, tables.as_ptr(), key) }.is_null());
        let custom = unsafe { lookup(2, tables.as_ptr(), key) };
        assert!(!custom.is_null());
        assert_eq!(unsafe { (*custom).table }, 12);
        assert_eq!(
            unsafe { std::ffi::CStr::from_ptr((*custom).words as *const _) },
            c"Test café"
        );
        // If another language/table resolves the same hash later, stock wins.
        let translated = [102u64, 202];
        let stock = unsafe { lookup(2, translated.as_ptr(), key) };
        assert!(!stock.is_null());
        assert_eq!(
            unsafe { std::ffi::CStr::from_ptr((*stock).words as *const _) },
            c"Car"
        );
        assert_eq!(unsafe { lookup(2, tables.as_ptr(), key) }, custom);
        assert!(unsafe { lookup(2, tables.as_ptr(), 9) }.is_null());
    }
}
