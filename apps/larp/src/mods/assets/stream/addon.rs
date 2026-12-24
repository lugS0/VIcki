//! Opt-in additive native resource pairs. No stock-slot edits.
//! Collection and MapTypesStore ABI cross-checked with the local game build
//! and VISE vise-vfs (leTiLav0, MIT). See docs/native-streaming.md.
use super::{BASE, Collection, ORIGINAL, RAW, RAW_TABLE, Register, Resource, STREAMS};
use std::{
    ffi::CString,
    fs::File,
    io::Read,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::atomic::Ordering::{Acquire, Release},
};

const NAME: &str = "vickimod_7u_crate";
const SHORT: u32 = 0x46c25808;
const LONG: u64 = 0x0adce584514cfef0;
const DRAWABLE: u32 = 2;
const DRAWABLE_STORE: usize = 0x0a92e7d0;
const DRAWABLE_TABLE: usize = 0x061ce820;
const MAP_TYPES: u32 = 0x4a;
const MAP_STORE: usize = 0x07c21ac8;
// The base constructor sets a temporary table at +0x05bb1f1b. Its caller
// installs the final table on the same object at +0x05bb1eb7.
const MAP_TABLE: usize = 0x061ceea0;
const LOCAL_MASK: u32 = 0x3fffff;
const INVALID: u32 = 0x0fff_ffff;
const ARMED: u32 = 1;
const REQUESTED: u32 = 2;
const LOADED: u32 = 3;
const REJECTED: u32 = 4;
mod registry;
use registry::{CATALOG, Model};
pub(in crate::mods::assets) use registry::{discover, enabled, prepare};
static PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn pending() -> bool {
    PENDING.load(Acquire)
}

#[cfg(feature = "playground-camera")]
#[unsafe(no_mangle)]
pub extern "C" fn vicki_playground_native_crate_v1() -> u32 {
    CATALOG
        .get()
        .filter(|c| c.legacy)
        .map_or(0, |c| c.status(LONG))
}

#[unsafe(no_mangle)]
pub extern "system" fn vicki_native_asset_status_v1(model: u64) -> u32 {
    CATALOG.get().map_or(0, |c| c.status(model))
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptHash(
        alg: usize,
        key: *const u8,
        key_len: u32,
        buf: *const u8,
        len: u32,
        out: *mut u8,
        out_len: u32,
    ) -> i32;
}
fn verified(bytes: &[u8], expected: &[u8; 32]) -> bool {
    let mut digest = [0u8; 32];
    let Ok(len) = u32::try_from(bytes.len()) else {
        return false;
    };
    // SAFETY: Windows SHA-256 pseudo-handle, no key, exact slice lengths.
    unsafe {
        if BCryptHash(
            65,
            std::ptr::null(),
            0,
            bytes.as_ptr(),
            len,
            digest.as_mut_ptr(),
            32,
        ) < 0
        {
            return false;
        }
    }
    &digest == expected
}

struct Pinned {
    _guard: File,
    path: CString,
    sys: u32,
    gfx: u32,
}

fn regular(path: &Path, dir: bool) -> Option<()> {
    let m = path.symlink_metadata().ok()?;
    (m.file_attributes() & 0x400 == 0 && if dir { m.is_dir() } else { m.is_file() }).then_some(())
}

fn single_link(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[derive(Default)]
    struct StandardInfo {
        allocation: i64,
        end: i64,
        links: u32,
        deleting: u8,
        directory: u8,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            handle: *mut std::ffi::c_void,
            class: u32,
            info: *mut StandardInfo,
            len: u32,
        ) -> i32;
    }
    let mut info = StandardInfo::default();
    // SAFETY: live read handle and FILE_STANDARD_INFO output for FileStandardInfo.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            1,
            &mut info,
            size_of::<StandardInfo>() as u32,
        )
    };
    ok != 0 && info.links == 1 && info.deleting == 0 && info.directory == 0
}

fn pin(
    folder: &Path,
    name: &str,
    ext: &str,
    hash: &[u8; 32],
    (key, long): (u32, u64),
    validate: bool,
) -> Option<Pinned> {
    let path = folder.join(format!("{name}.{ext}"));
    regular(&path, false)?;
    let label = path.to_str()?;
    if label.len() > 250 || !label.is_ascii() {
        return None;
    }
    let mut f = File::options().read(true).share_mode(1).open(&path).ok()?;
    let size = f.metadata().ok()?.len();
    if !single_link(&f) || !(32..=32 * 1024 * 1024).contains(&size) {
        return None;
    }
    let mut bytes = Vec::with_capacity(size as usize);
    f.read_to_end(&mut bytes).ok()?;
    if !verified(&bytes, hash) {
        return None;
    }
    let header = bytes.get(..16)?.try_into().ok()?;
    let sys = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let gfx = u32::from_le_bytes(bytes[12..16].try_into().ok()?);
    let r = Resource {
        key,
        long,
        kind: 0,
        sys,
        gfx,
    };
    if !r.accepts(header, size) || (ext == "ztyp") != (gfx & !15 == 0) {
        return None;
    }
    if validate && !super::identity::validate_archetype(&bytes, key, long) {
        return None;
    }
    Some(Pinned {
        _guard: f,
        path: CString::new(label).ok()?,
        sys,
        gfx,
    })
}

// Type lookups and registrations run serially on the bound title thread.
// The low 22 bits are the local slot. A valid existing slot is a conflict,
// including an unloaded one. The host never calls SetObjectHandle.
#[derive(Clone, Copy)]
struct Entry {
    handle: u32,
    module: usize,
    base: u32,
    hash: [u64; 2],
}

type Result<T> = std::result::Result<T, &'static str>;

fn map_store_identity(base: usize, module: usize, table: usize) -> bool {
    module == base + MAP_STORE && table == base + MAP_TABLE
}

impl Entry {
    unsafe fn bind(base: usize, raw: Collection, asset: &Model, map: bool) -> Result<Self> {
        // SAFETY: the raw collection table and GetEntryIndex target were
        // checked at binding time. The path and file stay pinned.
        unsafe {
            let p = &asset.files[map as usize];
            let bind: unsafe extern "system" fn(usize, *const i8) -> u16 =
                std::mem::transmute(raw.slot(0x2a8));
            let id = bind(raw.object, p.path.as_ptr());
            if id == u16::MAX {
                return Err("raw entry");
            }
            let handle = u32::from(id);
            let r = raw
                .info(base, handle, raw.field(0x2b0, handle))
                .ok_or("descriptor")?;
            tracing::info!(
                handle,
                kind = r.kind,
                short = r.key,
                long = r.long,
                sys = r.sys,
                gfx = r.gfx,
                "mods: native crate descriptor"
            );
            if r.key != asset.short
                || r.long != asset.key
                || r.kind != (if map { MAP_TYPES } else { DRAWABLE })
                || r.sys != p.sys
                || r.gfx != p.gfx
            {
                return Err("resource metadata");
            }
            let by_type: unsafe extern "system" fn(u32) -> usize =
                std::mem::transmute(base + 0x055aec90);
            let module = by_type(r.kind);
            if module == 0 {
                return Err("module");
            }
            let table = *(module as *const usize);
            tracing::info!(
                handle,
                module_rva = ?module.checked_sub(base),
                table_rva = ?table.checked_sub(base),
                "mods: native crate module"
            );
            let valid_module = if map {
                map_store_identity(base, module, table)
            } else {
                module == base + DRAWABLE_STORE && table == base + DRAWABLE_TABLE
            };
            if !valid_module {
                return Err("module table");
            }
            let version = *((module + 0x2c) as *const u32);
            let first = *((module + 8) as *const u32);
            tracing::info!(handle, version, first, "mods: native crate module range");
            if version != 0 && version != ((p.sys & 15) << 4 | (p.gfx & 15)) {
                return Err("resource version");
            }
            let uses_long: unsafe extern "system" fn(usize) -> u8 =
                std::mem::transmute(*((table + 0xc8) as *const usize));
            let hash = match uses_long(module) {
                0 => [3, u64::from(asset.short)],
                1 => [4, asset.key],
                _ => return Err("name hash"),
            };
            if first >= INVALID {
                return Err("module base");
            }
            Ok(Self {
                handle,
                module,
                base: first,
                hash,
            })
        }
    }

    unsafe fn lookup(self) -> Result<Option<u32>> {
        // SAFETY: exact version and initialized module from bind. The
        // module owns the hash table. The output is one local index.
        unsafe {
            let table = *(self.module as *const usize);
            let find: unsafe extern "system" fn(usize, *mut u32, *const [u64; 2]) =
                std::mem::transmute(*((table + 0x10) as *const usize));
            let mut local = 0;
            find(self.module, &mut local, &self.hash);
            let local = local & LOCAL_MASK;
            tracing::info!(
                handle = self.handle,
                local,
                first = self.base,
                key_kind = self.hash[0],
                "mods: native crate lookup"
            );
            if local == LOCAL_MASK {
                return Ok(None);
            }
            self.base
                .checked_add(local)
                .filter(|v| *v < INVALID)
                .map(Some)
                .ok_or("invalid lookup")
        }
    }
}

fn register_pair(
    pair: [Entry; 2],
    lookup: impl Fn(Entry) -> Result<Option<u32>>,
    register: impl Fn(Entry) -> u32,
) -> Result<u32> {
    if pair[0].handle == pair[1].handle || pair[0].module == pair[1].module {
        return Err("aliased descriptors");
    }
    for e in pair {
        if lookup(e)?.is_some() {
            return Err("occupied");
        }
    }
    let mut index = INVALID;
    for e in pair {
        if lookup(e)?.is_some() {
            return Err("changed before registration");
        }
        let assigned = register(e);
        tracing::info!(
            handle = e.handle,
            assigned,
            "mods: native crate registration result"
        );
        if assigned >= INVALID
            || assigned == index
            || assigned < e.base
            || assigned - e.base >= LOCAL_MASK
            || lookup(e)? != Some(assigned)
        {
            return Err("registration readback");
        }
        tracing::info!(handle = e.handle, assigned, "mods: native crate new slot");
        index = assigned;
    }
    Ok(index)
}

#[repr(C)]
struct Receipt {
    table: usize,
    capacity: u32,
    slot: u32,
    inserted: u8,
}

// Bind every file in this provider batch and reject occupied or aliased
// slots before registering anything. Recheck each lookup at submission.
unsafe fn bind_batch(base: usize, models: &[Model]) -> Result<Vec<[Entry; 2]>> {
    unsafe {
        let raw = Collection {
            object: *((base + RAW) as *const usize),
            table: base + RAW_TABLE,
        };
        if raw.object == 0
            || *(raw.object as *const usize) != raw.table
            || raw.slot(0x2a8) != base + 0x013def20
        {
            return Err("raw collection");
        }
        let mut pairs = Vec::with_capacity(models.len());
        let mut handles = std::collections::BTreeSet::new();
        for asset in models {
            let pair = [
                Entry::bind(base, raw, asset, false)?,
                Entry::bind(base, raw, asset, true)?,
            ];
            for e in pair {
                if !handles.insert(e.handle) || e.lookup()?.is_some() {
                    return Err("occupied or aliased resource");
                }
            }
            pairs.push(pair);
        }
        Ok(pairs)
    }
}

// SAFETY: called once per model on the verified image. Both files stay
// pinned and the trampoline is never passed a stock handle.
unsafe fn submit(base: usize, pair: [Entry; 2]) -> Result<u32> {
    unsafe {
        let trampoline = ORIGINAL.load(Acquire);
        if trampoline == 0 {
            return Err("registration unavailable");
        }
        let register: Register = std::mem::transmute(trampoline);
        let global = register_pair(
            pair,
            |e| e.lookup(),
            |e| {
                let mut out = INVALID;
                register(&mut out, e.handle);
                out
            },
        )?;
        let store = pair[1];
        if store.lookup()? != Some(global) {
            return Err("store identity");
        }
        // Match the game's file loader. Request only this new store entry,
        // retaining it until the process ends. Never unload a shared slot.
        let pool = *((store.module + 12) as *const u32);
        let id = ((pool & 63) << 22) | (global - store.base);
        let resolve: unsafe extern "system" fn(usize, u32) -> *mut u8 =
            std::mem::transmute(base + 0x04da24a0);
        let slot = resolve(store.module, id);
        if slot.is_null() {
            return Err("missing store slot");
        }
        let mut receipt = Receipt {
            table: 0,
            capacity: 0,
            slot: 0,
            inserted: 255,
        };
        let request: unsafe extern "system" fn(*mut Receipt, *const u32, *const u32, *const u16) =
            std::mem::transmute(base + 0x01a24810);
        *slot.add(12) |= 1;
        request(&mut receipt, &id, &global, &2);
        tracing::info!(
            global,
            id,
            inserted = receipt.inserted,
            "mods: native crate store receipt"
        );
        // Only a fresh insertion queues a load for this new global slot.
        if receipt.inserted != 1 {
            return Err("store request");
        }
        Ok(global)
    }
}

fn reject(batch: &[Model], reason: &str) {
    for asset in batch {
        asset.state.store(REJECTED, Release);
        tracing::warn!(model=%asset.name, reason, "mods: native crate registration stopped");
    }
}

pub(crate) fn tick(sequence: u64) {
    if !pending() || sequence < 60 || !sequence.is_multiple_of(10) {
        return;
    }
    let Some(catalog) = CATALOG.get() else { return };
    let base = BASE.load(Acquire);
    let mut submitted = false;
    for batch in &catalog.batches {
        let Some(pending) = batch
            .iter()
            .find(|m| matches!(m.state.load(Acquire), ARMED | REQUESTED))
        else {
            continue;
        };
        if base == 0 || sequence > 2400 {
            reject(batch, "registration timeout");
            continue;
        }
        // SAFETY: only the verified image can publish the catalog. The
        // scheduler serializes polls on its non-reentrant title thread.
        unsafe {
            if *((base + 0x0764b240) as *const usize) == 0
                || *((base + RAW) as *const usize) == 0
                || *((base + super::REGISTRY) as *const usize) == 0
            {
                return;
            }
            if pending.state.load(Acquire) == ARMED {
                if submitted {
                    continue;
                }
                submitted = true;
                let result=bind_batch(base,batch).and_then(|pairs|{
                    for (asset,pair) in batch.iter().zip(pairs) {
                        let index=submit(base,pair)?;
                        asset.index.store(index,Release);
                        tracing::info!(model=%asset.name, index, "mods: native crate MapTypesStore requested");
                    }
                    Ok(())
                });
                match result {
                    Ok(()) => {
                        for asset in batch {
                            asset.state.store(REQUESTED, Release);
                        }
                    }
                    Err(reason) => reject(batch, reason),
                }
            } else {
                let loaded: unsafe extern "system" fn(u32) -> u8 =
                    std::mem::transmute(base + 0x04e51f40);
                if batch.iter().all(|asset| {
                    let index = asset.index.load(Acquire);
                    index < INVALID && loaded(index) != 0
                }) {
                    for asset in batch {
                        let index = asset.index.load(Acquire);
                        asset.state.store(LOADED, Release);
                        tracing::info!(model=%asset.name,index, "mods: native crate MapTypesStore loaded");
                    }
                }
            }
        }
    }
    if !catalog
        .batches
        .iter()
        .flatten()
        .any(|m| matches!(m.state.load(Acquire), ARMED | REQUESTED))
    {
        PENDING.store(false, Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    fn pair() -> [Entry; 2] {
        [0, 1].map(|i| Entry {
            handle: i,
            module: i as usize + 1,
            base: i * 100,
            hash: [3, SHORT.into()],
        })
    }
    #[test]
    fn map_store_requires_final_table_on_the_correct_module() {
        let base = 0x140000000;
        let module = base + 0x07c21ac8;
        assert!(map_store_identity(base, module, base + 0x061ceea0));
        assert!(!map_store_identity(base, module, base + 0x061d0ed0));
        assert!(!map_store_identity(base, module + 8, base + 0x061ceea0));
    }
    #[test]
    fn pin_uses_the_complete_file() {
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let digest = registry::digest(hash).unwrap();
        assert!(verified(b"abc", &digest));
        assert!(!verified(b"abd", &digest));
        assert!(registry::digest(&hash[1..]).is_none());
    }
    #[test]
    fn either_existing_resource_blocks_the_entire_pair() {
        for i in 0..=1 {
            assert_eq!(
                register_pair(
                    pair(),
                    |e| Ok((e.handle == i).then_some(e.base)),
                    |_| panic!()
                ),
                Err("occupied")
            );
        }
    }
    #[test]
    fn missing_readback_or_invalid_id_stops_without_replay() {
        for result in [0, INVALID, u32::MAX] {
            let count = Cell::new(0);
            assert!(
                register_pair(
                    pair(),
                    |_| Ok(None),
                    |_| {
                        count.set(count.get() + 1);
                        result
                    }
                )
                .is_err()
            );
            assert_eq!(count.get(), 1);
        }
    }
    #[test]
    fn drawable_first_then_store_and_both_resolve() {
        let count = Cell::new(0);
        assert_eq!(
            register_pair(
                pair(),
                |e| Ok((e.handle < count.get()).then_some(e.base + 1)),
                |e| {
                    assert_eq!(e.handle, count.get());
                    count.set(count.get() + 1);
                    e.base + 1
                }
            ),
            Ok(101)
        );
    }
}
