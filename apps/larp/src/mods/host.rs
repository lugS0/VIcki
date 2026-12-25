//! Opt-in host services for directly loaded Windows modules. See docs/modding-api.md.
//! Plugins are trusted native code. The caller must supply valid, non-overlapping
//! spans, aligned outputs and the original context on every call.
pub(crate) mod game_events;
mod lifecycle;
mod mod_saves;
mod storage;
mod world_props;
#[cfg(test)]
mod tests;

use std::{
    ffi::c_void,
    path::{Path, PathBuf},
    ptr,
    sync::Mutex,
    time::{Duration, Instant},
};
use storage::Storage;
use vicki_mod_api::*;

struct Context {
    id: String,
    package: PathBuf,
    storage: Option<Storage>,
    #[cfg(test)]
    messages: Mutex<Vec<String>>,
    logs: Mutex<(Instant, u32)>,
    events: lifecycle::Events,
    save_schema: Mutex<Option<u32>>,
}

fn namespace(path: &Path) -> String {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if (1..=89).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !name.contains("..")
    {
        format!("plugin-{name}")
    } else {
        // Keep unusual filenames out of the filesystem namespace and logs.
        format!("plugin-{}", blake3::hash(name.as_bytes()).to_hex())
    }
}

impl Context {
    fn new(path: &Path, data: Option<PathBuf>) -> Self {
        let id = namespace(path);
        Self {
            package: path.parent().expect("absolute plugin path").to_owned(),
            storage: data.map(|root| Storage::new(root, &id)),
            id,
            #[cfg(test)]
            messages: Mutex::default(),
            logs: Mutex::new((Instant::now(), 0)),
            events: lifecycle::Events::default(),
            save_schema: Mutex::default(),
        }
    }

    fn table(&self) -> HostV1 {
        HostV1 {
            size: size_of::<HostV1>() as u32,
            abi_version: ABI_VERSION,
            context: ptr::from_ref(self).cast_mut().cast(),
            log_utf8,
            query,
        }
    }

    fn storage(&self) -> Result<&Storage, i32> {
        self.storage.as_ref().ok_or(IO_ERROR)
    }
}

// Mirrors the loader's process-lifetime module retention. Even on a declined
// init the module can have saved a pointer; never recycle it for another mod.
static ACTIVE: Mutex<Vec<&'static Context>> = Mutex::new(Vec::new());

// Share one namespace so a token from one service can never cancel another.
fn next_token() -> Result<u64, i32> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| LIMIT)
}

type Init = unsafe extern "system" fn(*const HostV1) -> bool;

fn start(path: &Path, data: Option<PathBuf>, init: Init) -> Option<&'static Context> {
    let plugin: &'static Context = Box::leak(Box::new(Context::new(path, data)));
    let host = Box::leak(Box::new(plugin.table()));
    // SAFETY: the opt-in export accepts a stable host pointer for this process.
    if !unsafe { init(host) } {
        plugin.events.discard();
        tracing::warn!(plugin = %plugin.id, "mod declined host initialization; skipping providers");
        return None;
    }
    Some(plugin)
}

/// # Safety
/// The module was loaded directly, stays resident and uses the documented ABI.
#[cfg(windows)]
pub(super) unsafe fn initialize(module: *mut c_void, path: &Path) -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }
    // SAFETY: live module and a static, NUL-terminated name.
    let address = unsafe { GetProcAddress(module, c"vicki_plugin_init_v1".as_ptr().cast()) };
    if address.is_null() {
        return true;
    }
    // SAFETY: the versioned symbol opts in to this signature.
    let init = unsafe { std::mem::transmute::<*mut c_void, Init>(address) };
    let data = larp_core::Config::load().ok().map(|config| config.data_dir);
    let Some(plugin) = start(path, data, init) else {
        return false;
    };
    ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(plugin);
    true
}

pub(crate) fn ready(tick_installed: bool) {
    let active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if tick_installed && (!active.is_empty() || crate::mods::assets::native_assets_pending()) {
        game_events::publish(&active);
    }
    // Legacy asset providers can run without a host plugin or a tick hook.
    // Closing also runs when suspension times out before plugin shutdown.
    larp_hle::modules::lifecycle::set_closing_observer(closing);
    if !active.is_empty() {
        larp_hle::modules::lifecycle::set_shutdown_observer(shutdown);
        mod_saves::start();
        for plugin in active {
            mod_saves::during_ready(plugin, || plugin.events.dispatch(READY));
        }
    }
    game_events::start();
}

fn closing() {
    game_events::close();
    crate::mods::assets::report_declines();
}

pub(crate) fn shutdown() {
    mod_saves::stop();
    game_events::close();
    let deadline = Instant::now() + Duration::from_millis(250);
    let active = std::mem::take(&mut *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()));
    if active.is_empty() {
        return;
    }
    // One budget across all mods, independent of the title suspend watchdog.
    // Never join a native listener that could be blocked indefinitely.
    let (done, completion) = std::sync::mpsc::sync_channel(1);
    let worker = std::thread::Builder::new()
        .name("mod-shutdown".into())
        .spawn(move || {
            for plugin in active.into_iter().rev() {
                if game_events::can_notify(plugin, deadline) {
                    plugin.events.dispatch(SHUTDOWN);
                }
            }
            let _ = done.send(());
        });
    if worker.is_err()
        || completion
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_err()
    {
        tracing::warn!("mod shutdown incomplete, continuing exit");
    }
}

// Keep Rust failures inside the host boundary. Invalid native addresses and
// exceptions escaping foreign callbacks cannot be recovered here.
fn status(f: impl FnOnce() -> Result<(), i32>) -> i32 {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(Ok(())) => OK,
        Ok(Err(code)) => code,
        Err(_) => IO_ERROR,
    }
}

unsafe fn context<'a>(raw: *mut c_void) -> Result<&'a Context, i32> {
    // SAFETY: the plugin must return the opaque context it received.
    unsafe { raw.cast::<Context>().as_ref() }.ok_or(INVALID)
}

unsafe fn text<'a>(ptr: *const u8, len: usize, max: usize) -> Result<&'a str, i32> {
    if ptr.is_null() || len == 0 {
        return Err(INVALID);
    }
    if len > max {
        return Err(LIMIT);
    }
    // SAFETY: the caller lends this readable span until the callback returns.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }).map_err(|_| INVALID)
}

unsafe extern "system" fn log_utf8(
    raw: *mut c_void,
    level: u32,
    message: *const u8,
    bytes: usize,
) -> i32 {
    status(|| {
        let plugin = unsafe { context(raw)? };
        let line = unsafe { text(message, bytes, 4096)? };
        if line.chars().any(char::is_control) || !matches!(level, LOG_INFO | LOG_WARN | LOG_ERROR) {
            return Err(INVALID);
        }
        let mut window = plugin.logs.lock().map_err(|_| IO_ERROR)?;
        if window.0.elapsed() >= Duration::from_secs(1) {
            *window = (Instant::now(), 0);
        }
        if window.1 >= 32 {
            return Err(LIMIT);
        }
        window.1 += 1;
        drop(window);
        #[cfg(test)]
        plugin.messages.lock().unwrap().push(line.into());
        match level {
            LOG_INFO => tracing::info!(plugin = %plugin.id, "{line}"),
            LOG_WARN => tracing::warn!(plugin = %plugin.id, "{line}"),
            _ => tracing::error!(plugin = %plugin.id, "{line}"),
        }
        Ok(())
    })
}

static PATHS: PathsV1 = PathsV1 {
    size: size_of::<PathsV1>() as u32,
    abi_version: ABI_VERSION,
    get: path_get,
};
static SETTINGS: SettingsV1 = SettingsV1 {
    size: size_of::<SettingsV1>() as u32,
    abi_version: ABI_VERSION,
    get: settings_get,
    set: settings_set,
};

// Experimental, single-provider service on the copied validation profile.
// Every frame is copied synchronously. No guest pointers cross into present.
#[repr(C)]
struct Indicators {
    size: u32,
    version: u32,
    submit: unsafe extern "system" fn(*mut c_void, *const larp_gpu::overlay::indicators::Anchor, usize, *const u8, usize) -> i32,
}

static INDICATORS: Indicators = Indicators {
    size: size_of::<Indicators>() as u32,
    version: ABI_VERSION,
    submit: submit_indicators,
};

fn indicators_enabled(plugin: &Context) -> bool {
    plugin.id == "plugin-vickimod_core.dll"
        && std::env::var("VICKI_WORLD_INDICATORS").as_deref() == Ok("1")
        && std::env::var("VICKIMOD_CORE_SAVE_PROFILE").as_deref() == Ok("7d")
}

unsafe extern "system" fn submit_indicators(
    raw: *mut c_void, points: *const larp_gpu::overlay::indicators::Anchor,
    count: usize, label: *const u8, bytes: usize,
) -> i32 {
    use larp_gpu::overlay::indicators;
    status(|| {
        // SAFETY: the trusted provider supplies its original context and
        // readable input spans for the duration of this synchronous call.
        if unsafe { context(raw)? }.id != "plugin-vickimod_core.dll" { return Err(UNAVAILABLE); }
        if count > indicators::LIMIT { return Err(LIMIT); }
        if count > 0 && (points.is_null() || !points.is_aligned()) { return Err(INVALID); }
        let anchors = if count == 0 { &[] } else { unsafe { std::slice::from_raw_parts(points, count) } };
        let label = if bytes == 0 { "" } else { unsafe { text(label, bytes, 96)? } };
        indicators::submit(anchors, label).then_some(()).ok_or(INVALID)
    })
}

unsafe extern "system" fn query(
    raw: *mut c_void,
    service: *const u8,
    bytes: usize,
    major: u32,
    min_size: u32,
    table: *mut *const c_void,
) -> i32 {
    status(|| {
        if table.is_null() {
            return Err(INVALID);
        }
        unsafe { table.write(ptr::null()) };
        let plugin = unsafe { context(raw)? };
        let name = unsafe { text(service, bytes, 64)? };
        if !name.is_ascii() || name.chars().any(char::is_control) {
            return Err(INVALID);
        }
        let (address, size) = match name {
            "mod_saves" if mod_saves::enabled() => (
                ptr::addr_of!(mod_saves::TABLE).cast::<c_void>(), mod_saves::TABLE.size,
            ),
            "world_props" if world_props::enabled(plugin) => (
                ptr::addr_of!(world_props::TABLE).cast(), world_props::TABLE.size,
            ),
            "world_indicators" if indicators_enabled(plugin) => (
                ptr::addr_of!(INDICATORS).cast(), INDICATORS.size,
            ),
            "game_state" => {
                let state = game_events::game_state(plugin, major, min_size)?;
                (ptr::from_ref(state).cast::<c_void>(), state.size)
            }
            "game_events" => {
                let service = game_events::service(plugin).ok_or(UNAVAILABLE)?;
                (ptr::from_ref(service).cast::<c_void>(), service.size)
            }
            "paths" => (ptr::addr_of!(PATHS).cast::<c_void>(), PATHS.size),
            "settings" => (ptr::addr_of!(SETTINGS).cast(), SETTINGS.size),
            "lifecycle" => (
                ptr::addr_of!(lifecycle::TABLE).cast(),
                lifecycle::TABLE.size,
            ),
            _ => return Err(UNAVAILABLE),
        };
        if major != ABI_VERSION || min_size > size {
            return Err(INCOMPATIBLE);
        }
        unsafe { table.write(address) };
        Ok(())
    })
}

unsafe fn output(
    out: *mut u8,
    capacity: usize,
    required: *mut usize,
    read: impl FnOnce() -> Result<String, i32>,
) -> i32 {
    status(|| {
        if required.is_null() {
            return Err(INVALID);
        }
        unsafe { required.write(0) };
        if out.is_null() && capacity != 0 {
            return Err(INVALID);
        }
        let value = read()?;
        unsafe { required.write(value.len()) };
        if capacity < value.len() {
            return Err(BUFFER_TOO_SMALL);
        }
        if !value.is_empty() {
            // SAFETY: the caller lends a writable output of at least capacity bytes.
            unsafe { ptr::copy_nonoverlapping(value.as_ptr(), out, value.len()) };
        }
        Ok(())
    })
}

unsafe extern "system" fn path_get(
    raw: *mut c_void,
    which: u32,
    out: *mut u8,
    capacity: usize,
    required: *mut usize,
) -> i32 {
    unsafe {
        output(out, capacity, required, || {
            let plugin = context(raw)?;
            let path = match which {
                PATH_PACKAGE => plugin.package.clone(),
                PATH_DATA => plugin.storage()?.data_dir()?,
                _ => return Err(INVALID),
            };
            path.into_os_string().into_string().map_err(|_| IO_ERROR)
        })
    }
}

unsafe extern "system" fn settings_get(
    raw: *mut c_void,
    key: *const u8,
    len: usize,
    out: *mut u8,
    capacity: usize,
    required: *mut usize,
) -> i32 {
    unsafe {
        output(out, capacity, required, || {
            context(raw)?.storage()?.get(text(key, len, 64)?)
        })
    }
}

unsafe extern "system" fn settings_set(
    raw: *mut c_void,
    key: *const u8,
    len: usize,
    json: *const u8,
    bytes: usize,
) -> i32 {
    status(|| unsafe {
        context(raw)?
            .storage()?
            .set(text(key, len, 64)?, text(json, bytes, 4096)?)
    })
}
