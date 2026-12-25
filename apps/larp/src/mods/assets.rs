//! Optional asset providers. Discover only directly loaded modules. Publish
//! their immutable catalog before title launch. See docs/asset-mods.md.
use larp_hle::modules::dstorage::asset_mods::Catalog;
use std::{
    collections::BTreeMap,
    ffi::c_void,
    sync::{Mutex, OnceLock, atomic::AtomicUsize},
};
mod stream;
#[cfg(windows)]
pub(crate) use stream::addon::{pending as native_assets_pending, tick as native_assets_tick};
pub(crate) use stream::report_declines;

#[cfg(not(windows))]
pub(crate) fn native_assets_pending() -> bool { false }

type Resolve = unsafe extern "system" fn(u32, u64, u32, u32, u32, *mut u8, usize) -> usize;
type EmitStream = unsafe extern "system" fn(*mut c_void, u32, Option<Resolve>) -> bool;
type EmitBlock = unsafe extern "system" fn(
    *mut c_void,
    *const u8,
    usize,
    u64,
    u64,
    u32,
    *const u8,
    *const u8,
    usize,
) -> bool;
type Query = unsafe extern "system" fn(*mut c_void, EmitStream, EmitBlock) -> bool;

type LongKey = unsafe extern "system" fn(u32) -> u64;
type Provider = (String, Query, Option<LongKey>);
static PROVIDERS: Mutex<Vec<Provider>> = Mutex::new(Vec::new());
static STREAMS: OnceLock<Streams> = OnceLock::new();
#[derive(Default)]
struct Streams {
    by_key: BTreeMap<u32, (String, Resolve)>,
    by_long: BTreeMap<u64, u32>,
    declines: BTreeMap<String, AtomicUsize>,
}
impl Streams {
    fn lookup(&self, key: u32, long: u64) -> Option<(u32, &str, Resolve)> {
        let selected = if key == 0 {
            *self.by_long.get(&long)?
        } else {
            key
        };
        let (name, f) = self.by_key.get(&selected)?;
        Some((selected, name, *f))
    }
}

#[cfg(windows)]
pub(super) unsafe fn discover(module: *mut c_void, path: &std::path::Path, name: String) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }
    // SAFETY: directly loaded resident module, versioned native ABI.
    let native = unsafe { GetProcAddress(module, c"vicki_native_assets_v1".as_ptr().cast()) };
    if !native.is_null() && let Some(folder) = path.parent() {
        // SAFETY: versioned export from the same resident native plugin.
        let query = unsafe {
            std::mem::transmute::<*mut c_void, vicki_mod_api::native_assets::Query>(native)
        };
        stream::addon::discover(name.clone(), folder.to_owned(), query);
    }
    // SAFETY: the existing replacement provider is independent of the add-on export.
    let address = unsafe { GetProcAddress(module, c"vicki_assets_v1".as_ptr().cast()) };
    if !address.is_null() {
        let query = unsafe { std::mem::transmute::<*mut c_void, Query>(address) };
        // SAFETY: optional companion on the same resident native provider.
        let symbol = unsafe { GetProcAddress(module, c"vicki_asset_key64_v1".as_ptr().cast()) };
        let long = (!symbol.is_null())
            .then(|| unsafe { std::mem::transmute::<*mut c_void, LongKey>(symbol) });
        PROVIDERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((name, query, long));
    }
}

struct Batch {
    keys: BTreeMap<u32, Resolve>,
    blocks: Catalog,
    invalid: bool,
}

unsafe extern "system" fn stream(ctx: *mut c_void, key: u32, resolve: Option<Resolve>) -> bool {
    // SAFETY: providers pass the synchronous query context unmodified.
    let batch = unsafe { &mut *ctx.cast::<Batch>() };
    batch.invalid |= key == 0
        || batch.keys.len() >= 4096
        || resolve.is_none_or(|f| batch.keys.insert(key, f).is_some());
    !batch.invalid
}

unsafe extern "system" fn block(
    ctx: *mut c_void,
    name: *const u8,
    len: usize,
    size: u64,
    offset: u64,
    encoded: u32,
    old: *const u8,
    new: *const u8,
    n: usize,
) -> bool {
    // SAFETY: all spans are borrowed for this call, with the original context.
    let b = unsafe { &mut *ctx.cast::<Batch>() };
    if old.is_null() || new.is_null() || name.is_null() || len > 128 || n > 64 << 20 {
        b.invalid = true;
    } else if !b.invalid {
        let (name, old, new) = unsafe {
            (
                std::slice::from_raw_parts(name, len),
                std::slice::from_raw_parts(old, n),
                std::slice::from_raw_parts(new, n),
            )
        };
        b.invalid = std::str::from_utf8(name).map_or(true, |s| {
            !b.blocks.insert(s, size, offset, encoded, old, new)
        });
    }
    !b.invalid
}

fn collect(providers: Vec<Provider>) -> (Catalog, Streams) {
    let mut blocks = Catalog::new();
    let mut streams = Streams::default();
    for (name, query, long) in providers {
        let mut batch = Batch {
            keys: BTreeMap::new(),
            blocks: Catalog::new(),
            invalid: false,
        };
        // SAFETY: trusted v1 providers complete synchronous emission before returning.
        let offered = unsafe { query((&raw mut batch).cast(), stream, block) };
        if !offered {
            continue;
        }
        let mut aliases = BTreeMap::new();
        if let Some(get) = long
            && !batch.invalid
        {
            for &key in batch.keys.keys() {
                // SAFETY: the provider just finished registering this key.
                let id = unsafe { get(key) };
                if id != 0
                    && (streams.by_long.contains_key(&id) || aliases.insert(id, key).is_some())
                {
                    batch.invalid = true;
                    break;
                }
            }
        }
        if batch.invalid
            || streams.by_key.len() + batch.keys.len() > 4096
            || batch
                .keys
                .keys()
                .any(|key| streams.by_key.contains_key(key))
            || !blocks.merge(batch.blocks)
        {
            tracing::warn!(provider=%name,"mods: invalid or conflicting asset batch");
            continue;
        }
        tracing::info!(provider=%name, streams=batch.keys.len(),long_keys=aliases.len(),"mods: registered asset provider");
        if !batch.keys.is_empty() {
            streams.declines.entry(name.clone()).or_default();
        }
        streams.by_long.append(&mut aliases);
        streams
            .by_key
            .extend(batch.keys.into_iter().map(|(k, f)| (k, (name.clone(), f))));
    }
    (blocks, streams)
}

/// # Safety
/// Called with the title's verified image hash and mapped base before startup.
pub(crate) unsafe fn install(hash: &str, base: usize) {
    let providers = std::mem::take(&mut *PROVIDERS.lock().unwrap_or_else(|e| e.into_inner()));
    #[cfg(windows)]
    let addon = stream::addon::enabled();
    #[cfg(not(windows))]
    let addon = false;
    if providers.is_empty() && !addon {
        return;
    }
    if !hash
        .eq_ignore_ascii_case("b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93")
    {
        tracing::warn!("mods: no asset adapter for this build");
        return;
    }
    let (blocks, streams) = collect(providers);
    if !streams.by_key.is_empty() || addon {
        if STREAMS.set(streams).is_err() {
            return;
        }
        // SAFETY: build checked above. No guest code is running.
        if !unsafe { stream::install(base) } {
            return;
        }
        #[cfg(windows)]
        if addon {
            stream::addon::prepare();
        }
    }
    blocks.install();
}

#[cfg(test)]
mod tests {
    use super::*;
    unsafe extern "system" fn noop(
        _: u32,
        _: u64,
        _: u32,
        _: u32,
        _: u32,
        _: *mut u8,
        _: usize,
    ) -> usize {
        0
    }
    unsafe extern "system" fn first(c: *mut c_void, s: EmitStream, _: EmitBlock) -> bool {
        unsafe { s(c, 17, Some(noop)) }
    }
    unsafe extern "system" fn second(c: *mut c_void, s: EmitStream, _: EmitBlock) -> bool {
        unsafe { s(c, 18, Some(noop)) && s(c, 17, Some(noop)) }
    }
    #[test]
    fn provider_conflicts_reject_the_whole_later_batch() {
        unsafe extern "system" fn alias(_: u32) -> u64 {
            0x1234567812345678
        }
        let (_, streams) = collect(vec![
            ("first".into(), first, Some(alias)),
            ("second".into(), second, None),
        ]);
        assert_eq!(streams.lookup(0, 0x1234567812345678).unwrap().0, 17);
        assert!(streams.lookup(0, 0x12345678).is_none());
        assert!(streams.lookup(18, 0x1234567812345678).is_none());
        assert_eq!(streams.by_key.len(), 1);
        assert_eq!(streams.by_key[&17].0, "first");
        assert!(streams.declines.contains_key("first"));
        assert!(!streams.declines.contains_key("second"));
    }
}
