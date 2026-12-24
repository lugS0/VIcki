//! Additive plain labels. Each accepted provider contributes immutable strings.
//! The title-facing fallback runs only after an unsuccessful table search.
use super::{Entry, Overrides, Replacement};
use std::{
    collections::BTreeMap,
    ffi::{CString, c_void},
    sync::{Mutex, OnceLock, atomic::Ordering},
};

type Emit = unsafe extern "system" fn(*mut c_void, *const u8, usize, *const u8, usize) -> bool;
type Read = unsafe extern "system" fn(u32, *mut u8, usize) -> usize;
pub(super) type Query = unsafe extern "system" fn(*mut c_void, Emit, Read) -> bool;

pub(super) static PROVIDERS: Mutex<Vec<(String, Query)>> = Mutex::new(Vec::new());
pub(super) type Catalog = BTreeMap<u32, Replacement>;
static CATALOG: OnceLock<Catalog> = OnceLock::new();
const MAX_LABELS: usize = 1024;
const MAX_TEXT: usize = 1024;

fn key(name: &[u8]) -> Option<u32> {
    if !name.starts_with(b"MOD_")
        || !(5..=64).contains(&name.len())
        || !name[4..]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
    {
        return None;
    }
    // Jenkins one-at-a-time, case folded as in the VIckiMOD SDK.
    let mut h = 0u32;
    for c in name {
        h = h.wrapping_add(u32::from(c.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    (h != 0).then_some(h)
}

#[derive(Default)]
struct Batch {
    labels: BTreeMap<u32, CString>,
    invalid: bool,
}
impl Batch {
    fn add(&mut self, name: &[u8], text: &[u8]) -> bool {
        let Some(id) = key(name) else { return false };
        if self.labels.len() >= MAX_LABELS
            || self.labels.contains_key(&id)
            || !(1..=MAX_TEXT).contains(&text.len())
            || !std::str::from_utf8(text).is_ok_and(|s| !s.chars().any(char::is_control))
        {
            return false;
        }
        let Ok(words) = CString::new(text) else {
            return false;
        };
        self.labels.insert(id, words);
        true
    }
    fn merge(self, into: &mut Catalog, overrides: &Overrides) -> bool {
        if self.invalid
            || self.labels.len() + into.len() > MAX_LABELS
            || self
                .labels
                .keys()
                .any(|k| into.contains_key(k) || overrides.by_key.contains_key(k))
        {
            return false;
        }
        into.extend(
            self.labels
                .into_iter()
                .map(|(id, words)| (id, Replacement::new(overrides.plain, words))),
        );
        true
    }
}

unsafe extern "system" fn emit(
    ctx: *mut c_void,
    name: *const u8,
    n: usize,
    text: *const u8,
    m: usize,
) -> bool {
    // SAFETY: the provider borrows the unchanged context only during this call.
    let Some(batch) = (unsafe { ctx.cast::<Batch>().as_mut() }) else {
        return false;
    };
    if batch.invalid
        || name.is_null()
        || text.is_null()
        || !(5..=64).contains(&n)
        || !(1..=MAX_TEXT).contains(&m)
    {
        batch.invalid = true;
        return false;
    }
    // SAFETY: the provider supplies live readable spans of these bounded lengths.
    batch.invalid = !unsafe {
        batch.add(
            std::slice::from_raw_parts(name, n),
            std::slice::from_raw_parts(text, m),
        )
    };
    !batch.invalid
}

pub(super) fn collect(providers: Vec<(String, Query)>, overrides: &Overrides) -> Catalog {
    let mut catalog = Catalog::new();
    for (name, query) in providers {
        let mut batch = Batch::default();
        // SAFETY: synchronous export, borrowed context and a process-lifetime reader.
        let offered = unsafe { query((&raw mut batch).cast(), emit, read) };
        let count = batch.labels.len();
        if batch.invalid || (offered && !batch.merge(&mut catalog, overrides)) {
            tracing::warn!(provider=%name, "mods: rejected invalid or conflicting additive labels");
        } else if offered && count > 0 {
            tracing::info!(provider=%name, count, "mods: registered additive labels");
        }
    }
    catalog
}

pub(super) fn publish(catalog: Catalog) {
    let count = catalog.len();
    if count > 0 && CATALOG.set(catalog).is_ok() {
        tracing::info!(count, "mods: additive labels ready");
    }
}

pub(super) fn fallback(key: u32) -> Option<&'static Entry> {
    let label = CATALOG.get()?.get(&key)?;
    if !label.reported.swap(true, Ordering::Relaxed) {
        tracing::info!(
            label = format_args!("{key:#010x}"),
            "mods: title requested additive label"
        );
    }
    Some(&label.entry)
}

// Plugin lookup reads only registered text. It does not consult the engine,
// mutate its locale state, call providers, or simulate a title lookup.
unsafe extern "system" fn read(key: u32, out: *mut u8, capacity: usize) -> usize {
    let Some(label) = CATALOG.get().and_then(|c| c.get(&key)) else {
        return 0;
    };
    let bytes = label._owner.as_bytes();
    if out.is_null() || capacity < bytes.len() {
        return 0;
    }
    // SAFETY: the requesting plugin lends a separate writable buffer of capacity bytes.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
    bytes.len()
}
#[cfg(test)]
pub(super) fn verify_reader(overrides: &Overrides) {
    unsafe extern "system" fn provider(ctx: *mut c_void, add: Emit, _read: Read) -> bool {
        let name = b"MOD_VICKIMOD_PLAYGROUND";
        let text = "Test café".as_bytes();
        unsafe { add(ctx, name.as_ptr(), name.len(), text.as_ptr(), text.len()) }
    }
    let mut buf = [0xcc; 12];
    let key = 0x20b8c4ee;
    let copy = |buf: &mut [u8], k| unsafe { read(k, buf.as_mut_ptr(), buf.len()) };
    assert_eq!(copy(&mut buf, key), 0);
    publish(collect(vec![("playground".into(), provider)], overrides));
    assert_eq!(copy(&mut buf[..9], key), 0);
    assert_eq!(copy(&mut buf, 8), 0);
    assert_eq!(buf, [0xcc; 12]);
    assert_eq!(copy(&mut buf, key), 10);
    assert_eq!(&buf[..10], "Test café".as_bytes());
    assert_eq!(&buf[10..], &[0xcc; 2]);
    assert!(
        !CATALOG.get().unwrap()[&key]
            .reported
            .load(Ordering::Relaxed)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_hash_and_real_collision_reject_the_whole_later_batch() {
        assert_eq!(key(b"MOD_VICKIMOD_PLAYGROUND"), Some(0x20b8c4ee));
        assert_eq!(key(b"MOD_TEST_220560"), Some(0x00fb2cbb));
        assert_eq!(key(b"MOD_TEST_228318"), Some(0x00fb2cbb));
        let mut old = super::super::Batch::default();
        assert!(old.add(0x20b8c4ee, b"old", b"new"));
        let overrides = Overrides::new(old, 12);
        let mut catalog = Catalog::new();
        let mut first = Batch::default();
        assert!(first.add(b"MOD_TEST_220560", b"Initial"));
        assert!(first.merge(&mut catalog, &overrides));
        for duplicate in [b"MOD_TEST_228318".as_slice(), b"MOD_VICKIMOD_PLAYGROUND"] {
            let mut second = Batch::default();
            assert!(second.add(b"MOD_UNRELATED", b"Unrelated"));
            assert!(second.add(duplicate, b"Collision"));
            assert!(!second.merge(&mut catalog, &overrides));
            assert_eq!(catalog.len(), 1);
            assert_eq!(catalog[&0x00fb2cbb]._owner.as_bytes(), b"Initial");
        }
    }

    #[test]
    fn invalid_names_text_or_lengths_poison_the_batch() {
        for name in [
            b"".as_slice(),
            b"MOD_",
            b"MOD_lower",
            b"STOCK",
            b"MOD_A.B",
            &[b'A'; 65],
        ] {
            assert!(key(name).is_none());
        }
        for value in [
            b"".as_slice(),
            b"bad\0",
            b"LF\n",
            b"\xff",
            &[b'x'; MAX_TEXT + 1],
        ] {
            let mut batch = Batch::default();
            let ctx = (&raw mut batch).cast();
            unsafe {
                assert!(emit(ctx, b"MOD_X".as_ptr(), 5, b"A".as_ptr(), 1));
                assert!(!emit(
                    ctx,
                    b"MOD_Y".as_ptr(),
                    5,
                    value.as_ptr(),
                    value.len()
                ));
                assert!(!emit(ctx, b"MOD_Z".as_ptr(), 5, b"A".as_ptr(), 1));
            }
            assert!(!batch.merge(&mut Catalog::new(), &Overrides::new(Default::default(), 12)));
        }
    }

    unsafe extern "system" fn declined(ctx: *mut c_void, add: Emit, _read: Read) -> bool {
        unsafe { add(ctx, b"MOD_X".as_ptr(), 5, b"A".as_ptr(), 1) };
        false
    }

    #[test]
    fn limits_and_provider_declines_are_atomic() {
        let overrides = Overrides::new(Default::default(), 12);
        assert!(collect(vec![("declined".into(), declined)], &overrides).is_empty());
        let mut batch = Batch::default();
        for i in 0..MAX_LABELS {
            assert!(batch.add(format!("MOD_LIMIT_{i}").as_bytes(), b"value"));
        }
        assert!(!batch.add(b"MOD_EXTRA", b"value"));
        let mut all = Catalog::new();
        assert!(batch.merge(&mut all, &overrides));
        let mut overflow = Batch::default();
        assert!(overflow.add(b"MOD_EXTRA", b"value"));
        assert!(!overflow.merge(&mut all, &overrides));
        assert_eq!(all.len(), MAX_LABELS);
    }
}
