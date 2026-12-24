use super::*;
use larp_hle::modules::xgamesave::{mod_saves as storage, slot_trace::Slot};
pub(super) use storage::{enabled, start, stop};

pub(super) static TABLE: ModSavesV1 = ModSavesV1 {
    size: size_of::<ModSavesV1>() as u32,
    abi_version: ABI_VERSION,
    register,
    read,
};

thread_local! {
    static READY_PLUGIN: std::cell::Cell<*const Context> = const { std::cell::Cell::new(ptr::null()) };
}

pub(super) fn during_ready(plugin: &Context, dispatch: impl FnOnce()) {
    READY_PLUGIN.set(plugin);
    dispatch();
    READY_PLUGIN.set(ptr::null());
}

#[derive(Default)]
struct Output {
    bytes: Option<Vec<u8>>,
    invalid: bool,
}
unsafe extern "system" fn emit(raw: *mut c_void, data: *const u8, len: usize) -> bool {
    // SAFETY: transient pointer supplied only to this synchronous capture.
    let out = unsafe { &mut *raw.cast::<Output>() };
    if out.invalid
        || out.bytes.is_some()
        || data.is_null()
        || !(1..=storage::MAX_BYTES).contains(&len)
    {
        out.invalid = true;
        return false;
    }
    out.bytes = Some(unsafe { std::slice::from_raw_parts(data, len) }.to_vec());
    true
}

fn snapshot(capture: SaveCapture, user: usize, slot: [u8; 8]) -> Option<Vec<u8>> {
    let mut out = Output::default();
    // SAFETY: the DLL and callback state live until process exit. Plugins
    // promise a thread-safe callback and may only emit during this call.
    let ok = unsafe {
        capture(
            user as *mut c_void,
            slot.as_ptr(),
            emit,
            ptr::from_mut(&mut out).cast(),
        )
    };
    out.bytes.filter(|_| ok && !out.invalid)
}

unsafe extern "system" fn register(
    raw: *mut c_void,
    schema: u32,
    capture: Option<SaveCapture>,
    user: *mut c_void,
) -> i32 {
    status(|| {
        let plugin = unsafe { context(raw)? };
        if !ptr::eq(READY_PLUGIN.get(), plugin) {
            return Err(UNAVAILABLE);
        }
        let capture = capture.ok_or(INVALID)?;
        let mut active = plugin.save_schema.lock().map_err(|_| IO_ERROR)?;
        if schema == 0 || active.is_some() {
            return Err(INVALID);
        }
        let user = user as usize;
        if !storage::register(&plugin.id, schema, move |slot| {
            snapshot(capture, user, slot)
        }) {
            return Err(LIMIT);
        }
        *active = Some(schema);
        Ok(())
    })
}

unsafe extern "system" fn read(
    raw: *mut c_void,
    scope: u64,
    slot: *const u8,
    generation: u64,
    receive: Option<SaveEmit>,
    user: *mut c_void,
) -> i32 {
    status(|| {
        let plugin = unsafe { context(raw)? };
        let receive = receive.ok_or(INVALID)?;
        if slot.is_null() {
            return Err(INVALID);
        }
        let schema = plugin
            .save_schema
            .lock()
            .map_err(|_| IO_ERROR)?
            .ok_or(UNAVAILABLE)?;
        let name = unsafe { slot.cast::<[u8; 8]>().read() };
        let bytes = storage::restore(Slot { scope, name }, generation, &plugin.id, schema)
            .ok_or(IO_ERROR)?;
        if !unsafe { receive(user, bytes.as_ptr(), bytes.len()) } {
            return Err(IO_ERROR);
        }
        Ok(())
    })
}

#[test]
fn capture_requires_one_valid_emission_and_success() {
    unsafe extern "system" fn test(
        user: *mut c_void,
        slot: *const u8,
        emit: SaveEmit,
        out: *mut c_void,
    ) -> bool {
        match user as usize {
            0 => true,
            1 => unsafe { emit(out, slot, 8) },
            2 => unsafe {
                emit(out, slot, 8);
                emit(out, slot, 8);
                true
            },
            3 => unsafe {
                emit(out, slot, 8);
                false
            },
            4 => unsafe { emit(out, slot, storage::MAX_BYTES + 1) },
            _ => unsafe { emit(out, slot, 0) },
        }
    }
    for i in 0..6 {
        let result = snapshot(test, i, *b"SARC0002");
        assert_eq!(result, (i == 1).then(|| b"SARC0002".to_vec()));
    }
}

#[test]
fn registration_is_scoped_to_ready_and_requires_both_switches() {
    const CHILD: &str = "VICKI_TEST_MOD_SAVE_API";
    if std::env::var_os(CHILD).is_none() {
        for (events, managed) in [("0", "0"), ("1", "0"), ("0", "1"), ("1", "1")] {
            let name = format!(
                "{}::registration_is_scoped_to_ready_and_requires_both_switches",
                module_path!().split_once("::").unwrap().1
            );
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name])
                .env(CHILD, "1")
                .env("VICKI_MOD_SAVES", managed)
                .env("VICKI_EXPERIMENTAL_SAVE_EVENTS", events)
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&result.stdout);
            assert!(
                result.status.success() && out.contains("1 passed"),
                "{out} {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        return;
    }
    unsafe extern "system" fn capture(
        _: *mut c_void,
        slot: *const u8,
        emit: SaveEmit,
        out: *mut c_void,
    ) -> bool {
        unsafe { emit(out, slot, 8) }
    }
    let plugin = Context::new(Path::new("mods/test.asi"), None);
    let table = plugin.table();
    let host = unsafe { Host::from_raw(&table) }.unwrap();
    if std::env::var("VICKI_MOD_SAVES").unwrap() != "1"
        || std::env::var("VICKI_EXPERIMENTAL_SAVE_EVENTS").unwrap() != "1"
    {
        assert!(matches!(host.mod_saves(), Err(UNAVAILABLE)));
        return;
    }
    start();
    let api = host.mod_saves().unwrap();
    let attempt =
        |schema| unsafe { (api.register)(host.context(), schema, Some(capture), ptr::null_mut()) };
    assert_eq!(attempt(1), UNAVAILABLE);
    during_ready(&plugin, || {
        assert_eq!(attempt(0), INVALID);
        assert_eq!(attempt(1), OK);
        assert_eq!(attempt(1), INVALID);
    });
    assert_eq!(attempt(1), UNAVAILABLE);
    stop();
}
