//! Optional named PSIN metadata overrides. Uses the verified retail local
//! device ABI (see VISE vise-vfs, linked in docs/asset-mods.md). This never
//! substitutes a packfile or changes an archive's storage requests.
use std::{
    collections::BTreeMap,
    ffi::{CString, c_void},
    fs::File,
    io::Read,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const THUNK: usize = 0x96_8480;
const BODY: usize = 0x96_8490;
const INSTANCE: usize = 0x78f_5eb0;
const VTABLE: usize = 0x62f_dae0;
const ENTRY: &[u8] = &[
    0xe9, 0x0b, 0, 0, 0, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc,
];
const LIMIT: usize = 256;
type Slots = [usize; 81];
type Emit = unsafe extern "system" fn(
    *mut c_void,
    *const u8,
    usize,
    *const u8,
    usize,
    *const u8,
    usize,
) -> bool;
type Query = unsafe extern "system" fn(*mut c_void, Emit) -> bool;
type GetDevice = unsafe extern "system" fn(*const u8, u8) -> usize;
static PROVIDERS: Mutex<Vec<(String, Query)>> = Mutex::new(Vec::new());
static STATE: OnceLock<State> = OnceLock::new();

#[cfg(windows)]
pub(super) unsafe fn discover(module: *mut c_void, name: String) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }
    // SAFETY: these trusted native modules stay resident until exit.
    let p = unsafe { GetProcAddress(module, c"vodka_loose_v1".as_ptr().cast()) };
    if !p.is_null() {
        let query = unsafe { std::mem::transmute::<*mut c_void, Query>(p) };
        PROVIDERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((name, query));
    }
}

struct Target {
    path: CString,
    _pin: File,
    opened: AtomicBool,
}

#[derive(Default)]
struct Names {
    // None marks a duplicate registration. Never guess between two files.
    parents: BTreeMap<String, Option<Target>>,
    reported: AtomicBool,
}

type Catalog = BTreeMap<String, Names>;

#[derive(Default)]
struct Batch {
    files: Vec<(String, String, Target)>,
    invalid: bool,
}

fn valid_component(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn valid_file(name: &str, suffix: &str) -> bool {
    name.strip_suffix(suffix)
        .is_some_and(|stem| valid_component(stem) && !stem.contains('.'))
}

fn psin(header: [u8; 8], size: u64) -> bool {
    let section = u64::from(u32::from_be_bytes(header[4..].try_into().unwrap()));
    &header[..4] == b"PSIN"
        && (32..=64 << 20).contains(&size)
        && section >= 16
        && section.is_multiple_of(16)
        && section + 8 <= size
}

fn pin(archive: &str, name: &str, path: &str) -> Option<(String, String, Target)> {
    let archive = archive.to_ascii_lowercase();
    let name = name.to_ascii_lowercase();
    let disk = Path::new(path);
    if !valid_file(&archive, ".rpf")
        || !valid_file(&name, ".zmt")
        || !disk.is_absolute()
        || !path.is_ascii()
        || !path.as_bytes()[0].is_ascii_alphabetic()
        || !path[1..].starts_with(':')
        || path[2..].contains(':')
        || !disk.file_name()?.to_str()?.eq_ignore_ascii_case(&name)
        || path.split(['/', '\\']).any(|s| s == ".." || s == ".")
    {
        return None;
    }
    // Keep the contents read-only through every subsequent title reopen.
    // No network/device paths or reparse points.
    for parent in disk.ancestors() {
        if parent.symlink_metadata().ok()?.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    let mut file = File::options().read(true).share_mode(1).open(disk).ok()?;
    let mut header = [0; 8];
    file.read_exact(&mut header).ok()?;
    if !psin(header, file.metadata().ok()?.len()) {
        return None;
    }
    Some((
        archive,
        name,
        Target {
            path: CString::new(path).ok()?,
            _pin: file,
            opened: AtomicBool::new(false),
        },
    ))
}

unsafe extern "system" fn emit(
    ctx: *mut c_void,
    archive: *const u8,
    a: usize,
    name: *const u8,
    n: usize,
    path: *const u8,
    p: usize,
) -> bool {
    // SAFETY: all pointers refer to the synchronous native provider call.
    let batch = unsafe { &mut *ctx.cast::<Batch>() };
    let valid = |ptr: *const u8, len| !ptr.is_null() && (1..=250).contains(&len);
    if batch.invalid
        || batch.files.len() >= LIMIT
        || !valid(archive, a)
        || !valid(name, n)
        || !valid(path, p)
    {
        batch.invalid = true;
        return false;
    }
    let parse = || unsafe {
        let src = std::str::from_utf8(std::slice::from_raw_parts(archive, a)).ok()?;
        let base = std::str::from_utf8(std::slice::from_raw_parts(name, n)).ok()?;
        let local = std::str::from_utf8(std::slice::from_raw_parts(path, p)).ok()?;
        pin(src, base, local)
    };
    if let Some(entry) = parse() {
        batch.files.push(entry);
        true
    } else {
        batch.invalid = true;
        false
    }
}

fn collect(providers: Vec<(String, Query)>) -> Catalog {
    let mut catalog = Catalog::new();
    let mut count = 0;
    for (name, query) in providers {
        let mut batch = Batch::default();
        // SAFETY: the provider finishes emission before returning.
        let offered = unsafe { query((&raw mut batch).cast(), emit) };
        if batch.invalid || count + batch.files.len() > LIMIT {
            tracing::warn!(provider=%name,"mods: rejected loose metadata batch");
            continue;
        }
        if !offered || batch.files.is_empty() {
            continue;
        }
        count += batch.files.len();
        tracing::info!(provider=%name,files=batch.files.len(),"mods: registered loose metadata provider");
        for (archive, file, target) in batch.files {
            let parents = &mut catalog.entry(file.clone()).or_default().parents;
            parents
                .entry(archive)
                .and_modify(|existing| {
                    tracing::warn!(%file,"mods: ambiguous loose metadata remains stock");
                    *existing = None;
                })
                .or_insert(Some(target));
        }
    }
    catalog
}

// The archive must be the immediate parent. Accept an extensionless
// parent only at the mount root. Reject dot traversal and empty segments.
fn parent(path: &str) -> Option<String> {
    let (mount, rest) = path.split_once(':')?;
    if !valid_component(mount) || mount.len() > 15 {
        return None;
    }
    let rest = rest.strip_prefix('/')?;
    if !rest.split('/').all(valid_component) {
        return None;
    }
    let (dirs, _) = rest.rsplit_once('/')?;
    let dir = dirs.rsplit('/').next()?;
    if valid_file(dir, ".rpf") {
        Some(dir.to_owned())
    } else if dirs == dir && !dir.contains('.') {
        Some(format!("{dir}.rpf"))
    } else {
        None
    }
}

fn select<'a>(catalog: &'a Catalog, raw: &[u8], read_only: u8) -> Option<&'a Target> {
    let last = raw.rsplit(|c| matches!(c, b'/' | b'\\' | b':')).next()?;
    if last.len() < 5 || !last[last.len() - 4..].eq_ignore_ascii_case(b".zmt") {
        return None;
    }
    let name = std::str::from_utf8(last).ok()?.to_ascii_lowercase();
    let names = catalog.get(&name)?;
    if read_only == 1
        && let Ok(s) = std::str::from_utf8(raw)
        && let Some(archive) = parent(&s.replace('\\', "/").to_ascii_lowercase())
        && let Some(Some(target)) = names.parents.get(&archive)
    {
        return Some(target);
    }
    if !names.reported.swap(true, Ordering::Relaxed) {
        tracing::info!(file=%name,read_only,"mods: metadata basename observed without a unique read-only archive match");
    }
    None
}

// On this build fiDeviceLocal is a single vtable pointer (its deleting
// destructor passes a size of eight). The wrapper is immutable for life.
#[repr(transparent)]
struct Device(usize);

struct State {
    get: GetDevice,
    local: usize,
    local_table: usize,
    native: Slots,
    device: Device,
    _slots: Box<Slots>,
    catalog: Catalog,
}

unsafe fn request(path: *const u8, read_only: u8) -> Option<(&'static State, &'static Target)> {
    let state = STATE.get()?;
    if path.is_null() {
        return None;
    }
    // SAFETY: the title supplies a C string. Do not read past its terminator.
    for len in 0..=1024 {
        if unsafe { *path.add(len) } == 0 {
            let raw = unsafe { std::slice::from_raw_parts(path, len) };
            return Some((state, select(&state.catalog, raw, read_only)?));
        }
    }
    None
}

unsafe extern "system" fn get_device(path: *const u8, read_only: u8) -> usize {
    let state = STATE.get().expect("installed before the title runs");
    // SAFETY: direct call to the unmodified body of the replaced jump.
    let stock = unsafe { (state.get)(path, read_only) };
    if unsafe { request(path, read_only) }.is_none() || stock == 0 {
        return stock;
    }
    // The singleton is initialized by the title after our install.
    if unsafe { (state.local as *const usize).read() } != state.local_table {
        return stock;
    }
    &raw const state.device as usize
}

fn opened(t: &Target, h: u64) -> u64 {
    if h == u64::MAX {
        tracing::warn!("mods: loose metadata open failed");
    } else if !t.opened.swap(true, Ordering::Relaxed) {
        tracing::info!("mods: loose metadata opened");
    }
    h
}

unsafe extern "system" fn open(_: usize, p: *const u8, read: u8, share: u32, flags: u32) -> u64 {
    let Some((s, t)) = (unsafe { request(p, read) }) else {
        return u64::MAX;
    };
    // SAFETY: call the verified original slot with the actual local device.
    let f = unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(usize, *const u8, u8, u32, u32) -> u64>(
            s.native[1],
        )
    };
    opened(t, unsafe {
        f(s.local, t.path.as_ptr().cast(), read, share, flags)
    })
}
unsafe extern "system" fn bulk(_: usize, p: *const u8, out: *mut u64) -> u64 {
    let Some((s, t)) = (unsafe { request(p, 1) }) else {
        return u64::MAX;
    };
    let f = unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(usize, *const u8, *mut u64) -> u64>(
            s.native[5],
        )
    };
    opened(t, unsafe { f(s.local, t.path.as_ptr().cast(), out) })
}
unsafe extern "system" fn query<const SLOT: usize>(_: usize, p: *const u8) -> u64 {
    let Some((s, t)) = (unsafe { request(p, 1) }) else {
        return 0;
    };
    let f = unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(usize, *const u8) -> u64>(
            s.native[SLOT],
        )
    };
    unsafe { f(s.local, t.path.as_ptr().cast()) }
}
unsafe extern "system" fn attrs(_: usize, p: *const u8) -> u32 {
    let Some((s, t)) = (unsafe { request(p, 1) }) else {
        return u32::MAX;
    };
    let f = unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(usize, *const u8) -> u32>(
            s.native[45],
        )
    };
    unsafe { f(s.local, t.path.as_ptr().cast()) }
}
unsafe extern "system" fn relative(_: usize, dest: *mut u8, cap: i32, src: *const u8) -> *const u8 {
    if dest.is_null() || cap <= 0 {
        return dest;
    }
    let bytes = unsafe { request(src, 1) }.map(|(_, t)| t.path.as_bytes_with_nul());
    // SAFETY: destination spans cap bytes per FixRelativeName. Never truncate.
    if let Some(b) = bytes
        && b.len() <= cap as usize
    {
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), dest, b.len()) }
    } else {
        unsafe { *dest = 0 }
    }
    dest
}

// The wrapper never owns the title's singleton or permits mutation and
// enumeration. Handle-based reads, async and close use the local methods.
extern "system" fn retain(this: usize, _: u32) -> usize {
    this
}
extern "system" fn fail_create(_: usize, _: *const u8) -> u64 {
    u64::MAX
}
extern "system" fn fail_create_ex(_: usize, _: *const u8, _: u32, _: u32) -> u64 {
    u64::MAX
}
extern "system" fn fail_write(_: usize, _: u64, _: *const u8, _: u32) -> u32 {
    u32::MAX
}
extern "system" fn fail_bulk_write(_: usize, _: u64, _: u64, _: *const u8, _: u32) -> u32 {
    u32::MAX
}
extern "system" fn deny(_: usize, _: *const u8) -> u8 {
    0
}
extern "system" fn deny_rename(_: usize, _: *const u8, _: *const u8) -> u8 {
    0
}
extern "system" fn deny_time(_: usize, _: *const u8, _: u64) -> u8 {
    0
}
extern "system" fn deny_attrs(_: usize, _: *const u8, _: u32) -> u8 {
    0
}
extern "system" fn fail_find(_: usize, _: *const u8, _: *mut c_void) -> u64 {
    u64::MAX
}
extern "system" fn fail_find_ex(_: usize, _: *const u8, _: *mut c_void, _: *mut c_void) -> u64 {
    u64::MAX
}

fn wrapper(native: Slots) -> Box<Slots> {
    let mut slots = Box::new(native);
    for (i, slot) in [
        (0, retain as *const ()),
        (1, open as *const ()),
        (5, bulk as *const ()),
        (7, fail_create as *const ()),
        (8, fail_create_ex as *const ()),
        (13, fail_bulk_write as *const ()),
        (14, fail_write as *const ()),
        (23, deny as *const ()),
        (24, deny_rename as *const ()),
        (26, deny as *const ()),
        (27, deny as *const ()),
        (28, query::<28> as *const ()),
        (31, query::<31> as *const ()),
        (33, query::<33> as *const ()),
        (34, deny_time as *const ()),
        (35, fail_find_ex as *const ()),
        (36, fail_find as *const ()),
        (40, relative as *const ()),
        (45, attrs as *const ()),
        (46, deny_attrs as *const ()),
    ] {
        slots[i] = slot as usize;
    }
    slots
}

/// # Safety
/// The image for this hash is mapped and relocated. No title thread runs yet.
pub(crate) unsafe fn install(hash: &str, base: usize) {
    let providers = std::mem::take(&mut *PROVIDERS.lock().unwrap_or_else(|e| e.into_inner()));
    if providers.is_empty() {
        return;
    }
    if !hash.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("mods: no loose metadata adapter for this build");
        return;
    }
    let catalog = collect(providers);
    if catalog.is_empty() {
        return;
    }
    // SAFETY: all RVAs are in this verified image. Compare the direct
    // methods, delegating Open/ReadFull/ResourceInfo slots and body first.
    let native = unsafe { ((base + VTABLE) as *const Slots).read() };
    let expected = [
        (0, 0xdaefe0),
        (1, 0x1b98040),
        (4, 0x588c430),
        (5, 0x28c8220),
        (6, 0x2758940),
        (9, 0x58f1870),
        (11, 0x28c6480),
        (28, 0x28c84e0),
        (31, 0x28c8530),
        (33, 0x28c8580),
        (45, 0x573d7f0),
        (53, 0x28c6a60),
    ];
    if expected
        .into_iter()
        .any(|(slot, rva)| native[slot] != base + rva)
        || unsafe { std::slice::from_raw_parts((base + BODY) as *const u8, 7) }
            != [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30]
    {
        tracing::warn!("mods: local metadata reader mismatch");
        return;
    }
    let slots = wrapper(native);
    let state = State {
        get: unsafe { std::mem::transmute::<usize, GetDevice>(base + BODY) },
        local: base + INSTANCE,
        local_table: base + VTABLE,
        native,
        device: Device(slots.as_ptr() as usize),
        _slots: slots,
        catalog,
    };
    if STATE.set(state).is_err() {
        return;
    }
    // SAFETY: replace checks the original jump and padding. Forward to its
    // exact body without relocating a relative instruction into a trampoline.
    match unsafe { larp_loader::replace(base + THUNK, ENTRY, get_device as *const () as usize) } {
        Ok(()) => tracing::info!("mods: named loose metadata ready"),
        Err(error) => tracing::warn!(%error,"mods: named loose metadata unavailable"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a trusted local loose metadata provider and an isolated profile"]
    fn local_loose_provider() {
        let dll = std::path::PathBuf::from(std::env::var_os("VODKA_TEST_LOOSE_DLL").unwrap());
        let mut textures = Vec::new();
        crate::mods::load_library(&dll, &mut textures).unwrap();
        let catalog = collect(std::mem::take(&mut *PROVIDERS.lock().unwrap()));
        assert!(!catalog.is_empty());
        for (name, entries) in &catalog {
            for (archive, entry) in &entries.parents {
                let file = entry.as_ref().expect("no conflicting provider");
                let path = format!("test:/nested/{archive}/{name}");
                let hit = select(&catalog, path.as_bytes(), 1).unwrap();
                assert!(std::ptr::eq(file, hit));
                assert!(select(&catalog, path.as_bytes(), 0).is_none());
                assert!(select(&catalog, format!("test:/{name}").as_bytes(), 1).is_none());
                println!(
                    "Verified named metadata {name} ({} bytes)",
                    file._pin.metadata().unwrap().len()
                );
            }
        }
    }
    fn fixture() -> Catalog {
        let mut cat = Catalog::new();
        let t = Target {
            path: CString::new(r"D:\fixture\meta.zmt").unwrap(),
            _pin: File::open(std::env::current_exe().unwrap()).unwrap(),
            opened: AtomicBool::new(false),
        };
        cat.entry("meta.zmt".into())
            .or_default()
            .parents
            .insert("sports.rpf".into(), Some(t));
        cat
    }

    #[test]
    fn require_parent_and_read_only() {
        let mut cat = fixture();
        for s in ["u:/nested/SPORTS.rpf/META.zmt", r"game:\sports\meta.zmt"] {
            assert!(select(&cat, s.as_bytes(), 1).is_some());
            assert!(select(&cat, s.as_bytes(), 0).is_none());
        }
        for s in [
            "no:/other.rpf/meta.zmt",
            "no:/meta.zmt",
            "sports:/meta.zmt",
            "u:/unknown/sports/meta.zmt",
            "u:/../sports.rpf/meta.zmt",
            "u:/sports.rpf/a/meta.zmt",
            "u://sports.rpf/meta.zmt",
            "u:/sports.rpf/meta.zmt.rpf",
            "u:/sports.rpf/meta.zmt:other",
            "u:/sports.rpf/copy_meta.zmt",
            "sports.rpf/meta.zmt",
            "u:/sports.rpf/meta.zmt/",
        ] {
            assert!(select(&cat, s.as_bytes(), 1).is_none(), "{s}");
        }
        cat.get_mut("meta.zmt")
            .unwrap()
            .parents
            .insert("sports.rpf".into(), None);
        assert!(select(&cat, b"u:/sports.rpf/meta.zmt", 1).is_none());
    }

    #[test]
    fn local_header_and_filename() {
        assert!(psin(*b"PSIN\0\0\0\x20", 40));
        assert!(!psin(*b"PSIN\0\0\0\x20", 32));
        assert!(!psin(*b"PSIN\0\0\0\x21", 48));
        assert!(!psin(*b"RSC8\0\0\0\x20", 48));
        assert!(!valid_file("meta.zmt.rpf", ".rpf"));
        assert!(!valid_file("a.b/../x.zmt", ".zmt"));
    }

    #[test]
    fn actual_device_wrappers_forward_only_the_verified_name() {
        unsafe extern "system" fn original(_: *const u8, _: u8) -> usize {
            77
        }
        unsafe extern "system" fn read(
            _: usize,
            path: *const u8,
            read: u8,
            share: u32,
            flags: u32,
        ) -> u64 {
            let name = unsafe { std::ffi::CStr::from_ptr(path.cast()) };
            if name.to_bytes() == br"D:\fixture\meta.zmt" && (read, share, flags) == (1, 3, 128) {
                42
            } else {
                u64::MAX
            }
        }
        let mut native = [0; 81];
        native[1] = read as *const () as usize;
        native[12] = 123;
        let slots = wrapper(native);
        assert_eq!(slots[12], 123);
        let local = Box::leak(Box::new(0usize));
        let address = local as *mut usize as usize;
        *local = 456;
        let state = State {
            get: original,
            local: address,
            local_table: 456,
            native,
            device: Device(slots.as_ptr() as usize),
            _slots: slots,
            catalog: fixture(),
        };
        assert!(STATE.set(state).is_ok());
        let good = c"u:/sports.rpf/meta.zmt".as_ptr().cast();
        let bad = c"u:/unrelated/meta.zmt".as_ptr().cast();
        unsafe {
            assert_eq!(get_device(good, 0), 77);
            assert_eq!(get_device(bad, 1), 77);
            let device = get_device(good, 1);
            assert_ne!(device, 77);
            let vtable = (*(device as *const Device)).0 as *const Slots;
            let f = std::mem::transmute::<
                usize,
                unsafe extern "system" fn(usize, *const u8, u8, u32, u32) -> u64,
            >((*vtable)[1]);
            assert_eq!(f(device, good, 1, 3, 128), 42);
            assert_eq!(f(device, good, 0, 3, 128), u64::MAX);
            assert_eq!(f(device, bad, 1, 3, 128), u64::MAX);
        }
    }
}
