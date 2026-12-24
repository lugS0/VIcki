//! One validation-only, additive resource pair. No stock-slot edits.
//! Collection and MapTypesStore ABI cross-checked with the local game build
//! and VISE vise-vfs (leTiLav0, MIT). See docs/native-streaming.md.
use super::{BASE, Collection, ORIGINAL, RAW, RAW_TABLE, Register, Resource, STREAMS};
use std::{
    env,
    ffi::CString,
    fs::File,
    io::Read,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{
            AtomicU32,
            Ordering::{Acquire, Release},
        },
    },
};

const NAME: &str = "six_7u_crate";
const SHORT: u32 = 0x97973514;
const LONG: u64 = 0xa10b030584397445;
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
static STATE: AtomicU32 = AtomicU32::new(0);
static INDEX: AtomicU32 = AtomicU32::new(INVALID);
static FILES: OnceLock<[Pinned; 2]> = OnceLock::new();

#[unsafe(no_mangle)]
pub extern "C" fn vodka_playground_native_crate_v1() -> u32 {
    STATE.load(Acquire)
}

pub(in crate::mods::assets) fn enabled() -> bool {
    env::var("VODKA_PLAYGROUND_NATIVE_CRATE").as_deref() == Ok("1")
        && env::var("SIX_PLAYGROUND_AUTOMATION").as_deref() == Ok("1")
        && env::var("SIX_CORE_SAVE_PROFILE").as_deref() == Ok("7d")
        && env::var("SIX_PLAYGROUND_SESSION")
            .is_ok_and(|s| s.len() == 32 && s.bytes().all(|v| v.is_ascii_hexdigit()))
        && env::current_exe()
            .is_ok_and(|p| p.file_name().is_some_and(|n| n == "vodka-playground.exe"))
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
fn verified(bytes: &[u8], expected: &str) -> bool {
    let mut digest = [0u8; 32];
    let Ok(len) = u32::try_from(bytes.len()) else {
        return false;
    };
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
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
    digest
        .iter()
        .enumerate()
        .all(|(i, b)| u8::from_str_radix(&expected[i * 2..i * 2 + 2], 16) == Ok(*b))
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

fn pin(folder: &Path, ext: &str, hash: &str) -> Option<Pinned> {
    let path = folder.join(format!("{NAME}.{ext}"));
    regular(&path, false)?;
    let label = path.to_str()?;
    if label.len() > 250 || !label.is_ascii() {
        return None;
    }
    let mut f = File::options().read(true).share_mode(1).open(&path).ok()?;
    let size = f.metadata().ok()?.len();
    if !(32..=32 * 1024 * 1024).contains(&size) {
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
        key: SHORT,
        long: LONG,
        kind: 0,
        sys,
        gfx,
    };
    if !r.accepts(header, size) || (ext == "ztyp") != (gfx & !15 == 0) {
        return None;
    }
    Some(Pinned {
        _guard: f,
        path: CString::new(label).ok()?,
        sys,
        gfx,
    })
}

fn preflight() -> Option<[Pinned; 2]> {
    let path = |k| env::var_os(k).map(PathBuf::from);
    let mods = path("LARP_MODS_DIR")?;
    let root = mods.parent()?;
    if !mods.is_absolute()
        || root.file_name()? != "validation-7d"
        || mods.file_name()? != "mods"
        || mods
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        || path("VODKA_VALIDATION_MODS_DIR")? != mods
        || path("LARP_DATA_DIR")? != root.join("data")
        || path("VODKA_VALIDATION_DATA_DIR")? != root.join("data")
    {
        return None;
    }
    let folder = mods.join("six_mods").join("native");
    for p in folder.ancestors().take(4) {
        regular(p, true)?;
    }
    let providers = STREAMS.get()?;
    if providers.lookup(SHORT, 0).is_some() || providers.lookup(0, LONG).is_some() {
        return None;
    }
    Some([
        pin(
            &folder,
            "zdr",
            &env::var("VODKA_PLAYGROUND_CRATE_ZDR_SHA256").ok()?,
        )?,
        pin(
            &folder,
            "ztyp",
            &env::var("VODKA_PLAYGROUND_CRATE_ZTYP_SHA256").ok()?,
        )?,
    ])
}
pub(in crate::mods::assets) fn prepare() {
    if let Some(pair) = preflight()
        && FILES.set(pair).is_ok()
    {
        STATE.store(ARMED, Release);
        tracing::info!("mods: native crate pair validated");
    } else {
        STATE.store(REJECTED, Release);
        tracing::warn!("mods: native crate preflight rejected");
    }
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
    unsafe fn bind(base: usize, raw: Collection, p: &Pinned, map: bool) -> Result<Self> {
        // SAFETY: the raw collection table and GetEntryIndex target were
        // checked at binding time. The path and file stay pinned.
        unsafe {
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
            if r.kind != (if map { MAP_TYPES } else { DRAWABLE })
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
                0 if r.key == SHORT => [3, u64::from(SHORT)],
                1 if r.long == LONG => [4, LONG],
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

// SAFETY: called once for the verified image and process, after both files
// are pinned. The original trampoline is never passed a stock handle.
unsafe fn submit(base: usize, files: &[Pinned; 2]) -> Result<u32> {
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
        let trampoline = ORIGINAL.load(Acquire);
        if trampoline == 0 {
            return Err("registration unavailable");
        }
        let register: Register = std::mem::transmute(trampoline);
        let pair = [
            Entry::bind(base, raw, &files[0], false)?,
            Entry::bind(base, raw, &files[1], true)?,
        ];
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

pub(crate) fn tick(sequence: u64) {
    let state = STATE.load(Acquire);
    if !matches!(state, ARMED | REQUESTED) || sequence < 60 || !sequence.is_multiple_of(10) {
        return;
    }
    let base = BASE.load(Acquire);
    let Some(files) = FILES.get() else { return };
    if base == 0 || sequence > 2400 {
        STATE.store(REJECTED, Release);
        tracing::warn!(state, "mods: native crate timed out");
        return;
    }
    // SAFETY: only the verified executable's install path arms this callback.
    // The event scheduler binds one thread and suppresses nested callbacks.
    unsafe {
        if *((base + 0x0764b240) as *const usize) == 0
            || *((base + RAW) as *const usize) == 0
            || *((base + super::REGISTRY) as *const usize) == 0
        {
            return;
        }
        if state == ARMED {
            match submit(base, files) {
                Ok(index) => {
                    INDEX.store(index, Release);
                    STATE.store(REQUESTED, Release);
                    tracing::info!(index, "mods: native crate MapTypesStore requested");
                }
                Err(reason) => {
                    STATE.store(REJECTED, Release);
                    tracing::warn!(reason, "mods: native crate registration stopped");
                }
            }
        } else {
            let index = INDEX.load(Acquire);
            let loaded: unsafe extern "system" fn(u32) -> u8 =
                std::mem::transmute(base + 0x04e51f40);
            if index < INVALID && loaded(index) != 0 {
                STATE.store(LOADED, Release);
                tracing::info!(index, "mods: native crate MapTypesStore loaded");
            }
        }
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
        assert!(verified(b"abc", hash));
        assert!(!verified(b"abd", hash));
        assert!(!verified(b"abc", &hash[1..]));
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
