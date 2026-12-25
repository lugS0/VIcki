//! Mount-time stock resource substitution. Collection ABI cross-checked with
//! VISE vise-vfs (leTiLav0, MIT) and this build's RegisterStreamingFile.
use super::{STREAMS, Streams};
#[cfg(windows)]
pub(super) mod addon;
#[cfg(windows)]
mod identity;
use std::{
    fs::File,
    io::Read,
    os::windows::fs::OpenOptionsExt,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

const REGISTER: usize = 0x0258e220;
const PROLOGUE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x48,
];
const RAW: usize = 0x07bc7fc0;
const RAW_TABLE: usize = 0x0631cdd0;
const REGISTRY: usize = 0x098d4b30;
const GET_COLLECTION: usize = 0x04efc9f0;
static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static TRACE: std::sync::OnceLock<std::collections::BTreeSet<(u32, u32)>> =
    std::sync::OnceLock::new();

pub(super) unsafe fn install(base: usize) -> bool {
    if let Ok(values) = std::env::var("VICKI_STREAM_TRACE") {
        let _ = TRACE.set(
            values
                .split(',')
                .filter_map(|item| {
                    let (a, b) = item.split_once('/')?;
                    Some((a.parse().ok()?, b.parse().ok()?))
                })
                .collect(),
        );
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: complete position-independent pushes and stack adjustment on
    // the verified retail build. The loader checks every byte before writing.
    match unsafe {
        larp_loader::detour(
            base + REGISTER,
            PROLOGUE,
            &[],
            register as *const () as usize,
            &ORIGINAL,
        )
    } {
        Ok(()) => {
            tracing::info!("mods: stream provider ready");
            true
        }
        Err(error) => {
            tracing::warn!(%error,"mods: stream registration unavailable");
            false
        }
    }
}

#[derive(Clone, Copy)]
struct Resource {
    kind: u32,
    key: u32,
    long: u64,
    sys: u32,
    gfx: u32,
}
impl Resource {
    fn compatible(self, other: Self) -> bool {
        self.kind == other.kind
            && (self.key != 0 || self.long != 0)
            && (self.key == 0 || self.key == other.key)
            && (self.long == 0 || self.long == other.long)
            && self.sys & 0x8000000f == other.sys & 0x8000000f
            && self.gfx & 15 == other.gfx & 15
    }
    fn accepts(self, header: [u8; 16], size: u64) -> bool {
        let word = |at| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
        let (sys, gfx) = (word(8), word(12));
        let (a, b) = (sys & 0x7ffffff0, gfx & 0xfffffff0);
        let page = |n: u32| n <= 65536 || n.is_multiple_of(65536);
        &header[..4] == b"RSC8"
            && word(4) == (0x1f00 | ((sys & 15) << 4) | (gfx & 15))
            && a > 0
            && page(a)
            && page(b)
            && 16 + u64::from(a) + u64::from(b) == size
            && self.compatible(Self { sys, gfx, ..self })
    }
}

// SAFETY for Collection operations: both instances belong to this game's
// registration call. Use only known resource implementations on this build.
#[derive(Clone, Copy)]
struct Collection {
    object: usize,
    table: usize,
}
impl Collection {
    unsafe fn slot(self, offset: usize) -> usize {
        unsafe { ((self.table + offset) as *const usize).read() }
    }
    unsafe fn field(self, offset: usize, handle: u32) -> u32 {
        let f = unsafe {
            std::mem::transmute::<usize, unsafe extern "system" fn(usize, u32) -> u32>(
                self.slot(offset),
            )
        };
        unsafe { f(self.object, handle) }
    }
    unsafe fn long(self, handle: u32) -> u64 {
        // SAFETY: the stock and loose registration paths use this same slot.
        unsafe {
            std::mem::transmute::<usize, unsafe extern "system" fn(usize, u32) -> u64>(
                self.slot(0x2b8),
            )(self.object, handle)
        }
    }
    unsafe fn info(self, base: usize, handle: u32, key: u32) -> Option<Resource> {
        let (is, info) = if handle >> 16 == 0 {
            (0x000f63b0, 0x02a89a40)
        } else {
            (0x05523db0, 0x04efca60)
        };
        // SAFETY: the game uses these exact virtual functions and a two-word
        // output in RegisterStreamingFile. Skip other collection classes.
        unsafe {
            if self.slot(0x308) != base + is || self.slot(0x318) != base + info {
                return None;
            }
            let check = std::mem::transmute::<usize, unsafe extern "system" fn(usize, u32) -> u8>(
                base + is,
            );
            if check(self.object, handle) == 0 {
                return None;
            }
            let get = std::mem::transmute::<
                usize,
                unsafe extern "system" fn(usize, *mut u32, u32) -> *mut u32,
            >(base + info);
            let mut words = [0u32; 2];
            get(self.object, words.as_mut_ptr(), handle);
            let [sys, gfx] = words;
            let kind = self.field(0x2c0, handle);
            if kind >= 255 || sys & 0x7ffffff0 == 0 {
                return None;
            }
            let long = self.long(handle);
            Some(Resource {
                kind,
                key,
                long,
                sys,
                gfx,
            })
        }
    }
}

fn checked_file(path: &str, stock: Resource) -> Option<(File, u32, u32)> {
    let p = Path::new(path);
    if !p.is_absolute()
        || path.contains('\0')
        || !path.is_ascii()
        || !p.extension()?.to_str()?.starts_with('z')
    {
        return None;
    }
    let mut f = File::options().read(true).share_mode(1).open(p).ok()?;
    let mut h = [0; 16];
    f.read_exact(&mut h).ok()?;
    stock.accepts(h, f.metadata().ok()?.len()).then_some((
        f,
        u32::from_le_bytes(h[8..12].try_into().ok()?),
        u32::from_le_bytes(h[12..16].try_into().ok()?),
    ))
}

impl Streams {
    fn declined(&self, provider: &str, stock: Resource) {
        if let Some(count) = self.declines.get(provider) {
            count.fetch_add(1, Ordering::Relaxed);
        }
        tracing::debug!(
            %provider,
            key = stock.key,
            kind = stock.kind,
            sys = stock.sys,
            gfx = stock.gfx,
            "mods: provider declined stream"
        );
    }
}

pub(crate) fn report_declines() {
    let Some(streams) = STREAMS.get() else { return };
    for (provider, count) in &streams.declines {
        // More than one exit path can signal closing for the same session.
        let declined = count.swap(0, Ordering::Relaxed);
        if declined != 0 {
            tracing::info!(%provider, declined, "mods: stream declines this session");
        }
    }
}

unsafe fn replacement(handle: u32) -> Option<u32> {
    if handle >> 16 == 0 {
        return None;
    }
    let streams = STREAMS.get()?;
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the title supplied a valid collection handle and the original
    // registration function will make these same calls. Never change a live slot.
    unsafe {
        let registry = *((base + REGISTRY) as *const usize);
        if registry == 0 {
            return None;
        }
        let get = std::mem::transmute::<usize, unsafe extern "system" fn(usize, u32) -> usize>(
            base + GET_COLLECTION,
        );
        let object = get(registry, handle);
        if object == 0 {
            return None;
        }
        let col = Collection {
            object,
            table: *(object as *const usize),
        };
        if TRACE.get().is_some() {
            static SEEN: AtomicUsize = AtomicUsize::new(0);
            let count = SEEN.fetch_add(1, Ordering::Relaxed) + 1;
            if count.is_power_of_two() {
                tracing::info!(
                    count,
                    handle,
                    table = col.table.wrapping_sub(base),
                    "mods: stock registrations"
                );
            }
        }
        if col.table == 0 || col.slot(0x318) != base + 0x04efca60 {
            return None;
        }
        let key = col.field(0x2b0, handle);
        if let Some(filter) = TRACE.get() {
            static COUNTS: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];
            let kind = col.field(0x2c0, handle);
            let count = COUNTS[kind.min(255) as usize].fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(r) = col.info(base, handle, key) {
                if count.is_power_of_two()
                    || filter.iter().any(|(sys, _)| *sys == r.sys & 0x7ffffff0)
                {
                    tracing::info!(
                        handle,
                        key,
                        long = r.long,
                        kind,
                        sys = r.sys,
                        gfx = r.gfx,
                        count,
                        "mods: resource trace"
                    );
                }
            } else if count == 1 {
                tracing::info!(handle, key, kind, "mods: non-resource trace");
            }
        }
        let alias = if key == 0 && !streams.by_long.is_empty() {
            col.long(handle)
        } else {
            0
        };
        let (selected, provider, resolve) = streams.lookup(key, alias)?;
        let Some(stock) = col.info(base, handle, key) else {
            tracing::warn!(%provider,key,"mods: missing stock resource descriptor");
            return None;
        };
        let raw = *((base + RAW) as *const usize);
        if raw == 0 || *(raw as *const usize) != base + RAW_TABLE {
            tracing::warn!(%provider,key,"mods: loose collection unavailable at mount");
            return None;
        }
        let raw = Collection {
            object: raw,
            table: base + RAW_TABLE,
        };
        let mut buf = [0u8; 251];
        let n = resolve(
            selected,
            stock.long,
            stock.kind,
            stock.sys,
            stock.gfx,
            buf.as_mut_ptr(),
            250,
        );
        if !(1..=250).contains(&n) {
            streams.declined(provider, stock);
            return None;
        }
        buf[n] = 0;
        let path = std::str::from_utf8(&buf[..n]).ok()?;
        let Some((file, sys, gfx)) = checked_file(path, stock) else {
            tracing::warn!(%provider,key,"mods: incompatible loose resource");
            return None;
        };
        let bind = std::mem::transmute::<usize, unsafe extern "system" fn(usize, *const u8) -> u16>(
            raw.slot(0x2a8),
        );
        let index = bind(raw.object, buf.as_ptr());
        if index == u16::MAX {
            tracing::warn!(%provider,key,"mods: game declined loose path");
            return None;
        }
        let id = u32::from(index);
        let Some(loose) = raw.info(base, id, raw.field(0x2b0, id)) else {
            tracing::warn!(%provider,key,id,"mods: invalid loose descriptor");
            return None;
        };
        if loose.key != selected || !stock.compatible(loose) || loose.sys != sys || loose.gfx != gfx
        {
            tracing::warn!(%provider,key,long=stock.long,kind=stock.kind,sys,gfx,raw_key=loose.key,raw_long=loose.long,raw_kind=loose.kind,raw_sys=loose.sys,raw_gfx=loose.gfx,"mods: raw resource identity mismatch");
            return None;
        }
        tracing::info!(%provider,asset=path.rsplit(['/', '\\']).next(),key,"mods: mounting loose resource");
        // RawStreamer will reopen the file later. Pin the validated bytes
        // against writes and deletion through the last streaming request.
        static PINS: std::sync::Mutex<std::collections::BTreeMap<u32, File>> =
            std::sync::Mutex::new(std::collections::BTreeMap::new());
        PINS.lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(id)
            .or_insert(file);
        Some(id)
    }
}

// RegisterStreamingFile writes the streaming index to its first argument.
// Its exits do not produce a common pointer result. Forward RAX unchanged:
// the new-entry path can leave 0xffffffff there even on a successful mount.
type Register = unsafe extern "system" fn(*mut u32, u32) -> usize;

unsafe extern "system" fn register(out: *mut u32, handle: u32) -> usize {
    // SAFETY: the detour publishes the trampoline before the title starts.
    unsafe {
        let original = std::mem::transmute::<usize, Register>(ORIGINAL.load(Ordering::Acquire));
        forward(original, out, handle, replacement(handle))
    }
}

// SAFETY: caller supplies the native trampoline and its original output slot.
// All normal exits on this build write the index (or its invalid sentinel).
unsafe fn forward(original: Register, out: *mut u32, handle: u32, loose: Option<u32>) -> usize {
    // Register exactly once. Retrying could overwrite a live slot.
    let result = unsafe { original(out, loose.unwrap_or(handle)) };
    if let Some(id) = loose {
        let index = if out.is_null() {
            u32::MAX
        } else {
            // SAFETY: the original call initialized this caller-owned slot.
            unsafe { out.read_unaligned() }
        };
        if index < 0x0fff_ffff {
            tracing::info!(handle, id, index, "mods: loose resource registered");
        } else {
            tracing::warn!(
                handle,
                id,
                index,
                "mods: loose resource registration failed"
            );
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_declines_log_details_only_at_debug_and_summarize_once() {
        // Isolate the process-wide provider table and the real runtime log filter.
        const CHILD: &str = "VICKI_TEST_STREAM_DECLINES";
        if std::env::var_os(CHILD).is_some() {
            larp_core::logging::init();
            let mut streams = Streams::default();
            for name in ["vehicles", "unused"] {
                streams.declines.entry(name.into()).or_default();
            }
            let streams = STREAMS.get_or_init(|| streams);
            crate::mods::host::ready(false);
            let stock = Resource {
                key: 0,
                long: 1,
                kind: 17,
                sys: 544,
                gfx: 6225926,
            };
            for _ in 0..362 {
                streams.declined("vehicles", stock);
            }
            // Exercise the closing observer even without a tick or plugin shutdown.
            larp_hle::modules::lifecycle::drain_saves();
            larp_hle::modules::lifecycle::drain_saves();
            larp_core::logging::flush();
            return;
        }
        for level in ["info", "info,vicki::mods::assets::stream=debug"] {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "stream_declines_log_details_only_at_debug_and_summarize_once",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("LARP_LOG", level)
                .env("LARP_SYNC_LOG", "1")
                .env_remove("LARP_LOG_FILE")
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&result.stderr);
            assert!(result.status.success(), "{log}");
            let mut summaries = log
                .lines()
                .filter(|s| s.contains("stream declines this session"));
            let summary = summaries.next().expect("missing stream summary");
            assert!(
                summary.contains("INFO") && summary.contains("vehicles") && summary.contains("362")
            );
            assert!(summaries.next().is_none());
            let mut details = log
                .lines()
                .filter(|s| s.contains("provider declined stream"));
            let debug = cfg!(feature = "diagnostics") && level != "info";
            assert_eq!(details.clone().count(), if debug { 362 } else { 0 });
            assert!(details.all(|s| s.contains("DEBUG")));
        }
    }

    #[test]
    fn registration_uses_output_slot_and_forwards_opaque_return() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn original(out: *mut u32, handle: u32) -> usize {
            CALLS.fetch_add(1, Ordering::Relaxed);
            // SAFETY: the test passes a writable u32 for each call.
            unsafe { out.write(handle) };
            // Regression: this register value was dereferenced by the hook.
            0xffff_ffff
        }
        for (loose, expected) in [(Some(7), 7), (Some(0x0fff_ffff), 0x0fff_ffff), (None, 123)] {
            let mut slot = 0;
            let result = unsafe { forward(original, &mut slot, 123, loose) };
            assert_eq!(slot, expected);
            assert_eq!(result, 0xffff_ffff);
        }
        assert_eq!(CALLS.load(Ordering::Relaxed), 3);
    }

    #[test]
    #[ignore = "requires a trusted local provider and an isolated profile"]
    fn local_asset_provider() {
        let dll = std::path::PathBuf::from(std::env::var_os("VICKI_TEST_ASSET_DLL").unwrap());
        let cases =
            std::fs::read_to_string(std::env::var_os("VICKI_TEST_ASSET_CASES").unwrap()).unwrap();
        let mut textures = Vec::new();
        crate::mods::load_library(&dll, &mut textures).unwrap();
        let providers = std::mem::take(&mut *super::super::PROVIDERS.lock().unwrap());
        let (_blocks, streams) = super::super::collect(providers);
        assert!(!streams.by_key.is_empty());
        assert_eq!(streams.by_key.len(), cases.lines().count());
        for (&long, &short) in &streams.by_long {
            assert_eq!(streams.lookup(0, long).unwrap().0, short);
        }
        for line in cases.lines() {
            let fields: Vec<_> = line.split_whitespace().collect();
            let key = fields[0].parse().unwrap();
            let sys = fields[1].parse::<u32>().unwrap() | 3;
            let gfx = fields[2].parse::<u32>().unwrap() | 2;
            let mut buf = [0u8; 251];
            let f = streams.by_key[&key].1;
            let long = streams
                .by_long
                .iter()
                .find_map(|(&id, &short)| (short == key).then_some(id))
                .unwrap_or(0);
            // Size mismatch must not supply a path. Version nibbles are
            // synthetic. Never install files created by this test.
            assert_eq!(
                unsafe { f(key, long, 1, sys + 16, gfx, buf.as_mut_ptr(), 250) },
                0
            );
            let n = unsafe { f(key, long, 1, sys, gfx, buf.as_mut_ptr(), 250) };
            assert!((1..=250).contains(&n));
            let path = std::str::from_utf8(&buf[..n]).unwrap();
            assert_eq!(Path::new(path).file_name().unwrap(), fields[3]);
            let (file, _, _) = checked_file(
                path,
                Resource {
                    kind: 1,
                    key,
                    long,
                    sys,
                    gfx,
                },
            )
            .unwrap();
            assert!(File::options().write(true).open(path).is_err());
            drop(file);
        }
        println!(
            "Verified {} stream callbacks, {} aliases and stock-size refusals",
            streams.by_key.len(),
            streams.by_long.len()
        );
    }
    #[test]
    fn versions_sizes_and_identity() {
        let s = Resource {
            key: 1,
            long: 2,
            kind: 3,
            sys: 0x43,
            gfx: 0x22,
        };
        let mut h = *b"RSC82\x1f\0\0C\0\0\0\x22\0\0\0";
        assert!(s.accepts(h, 112));
        assert!(!s.accepts(h, 111));
        h[4] += 1;
        assert!(!s.accepts(h, 112));
        assert!(!s.compatible(Resource { long: 3, ..s }));
        let long_only = Resource { key: 0, ..s };
        assert!(long_only.compatible(s));
        assert!(!long_only.compatible(Resource { long: 3, ..s }));
        assert!(
            !Resource {
                key: 0,
                long: 0,
                ..s
            }
            .compatible(s)
        );
        assert!(!s.compatible(Resource { kind: 5, ..s }));
        assert!(s.compatible(Resource { gfx: 0x10002, ..s }));
    }
}
