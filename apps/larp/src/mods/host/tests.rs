use super::*;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};

fn plugin(name: &str) -> Context {
    Context::new(&std::env::temp_dir().join(name), None)
}

#[test]
fn distinct_namespaces_and_checked_queries() {
    let first = plugin("One.dll");
    let second = plugin("one.asi");
    assert_eq!(first.id, "plugin-one.dll");
    assert_ne!(first.id, second.id);
    assert_ne!(first.table().context, second.table().context);
    assert_eq!(plugin("ONE.DLL").id, first.id);
    assert!(!plugin("a .. b.dll").id.contains(".."));
    let host = first.table();
    for (name, major, size, result) in [
        ("paths", 1, size_of::<PathsV1>() as u32, OK),
        ("lifecycle", 1, 8, OK),
        ("settings", 1, 8, OK),
        ("settings", 2, 8, INCOMPATIBLE),
        ("settings", 1, u32::MAX, INCOMPATIBLE),
        ("Settings", 1, 8, UNAVAILABLE),
        ("game_state", 1, 8, UNAVAILABLE),
        ("world_indicators", 1, 8, UNAVAILABLE),
        ("", 1, 8, INVALID),
        ("x\0", 1, 8, INVALID),
    ] {
        let mut out = ptr::dangling::<c_void>();
        let code = unsafe {
            (host.query)(
                host.context,
                name.as_ptr(),
                name.len(),
                major,
                size,
                &mut out,
            )
        };
        assert_eq!(code, result, "{name}");
        assert_eq!(out.is_null(), result != OK);
    }
}

#[test]
fn path_output_is_sized_without_partial_writes() {
    let plugin = plugin("vehicles.asi");
    let table = plugin.table();
    let host = unsafe { Host::from_raw(&table) }.unwrap();
    let paths = host.paths().unwrap();
    let get = |which, out, cap, n| unsafe { (paths.get)(host.context(), which, out, cap, n) };
    let mut n = 99;
    assert_eq!(
        get(PATH_PACKAGE, ptr::null_mut(), 0, &mut n),
        BUFFER_TOO_SMALL
    );
    assert_eq!(n, plugin.package.to_str().unwrap().len());
    let mut bytes = vec![0x55; n + 1];
    assert_eq!(
        get(PATH_PACKAGE, bytes.as_mut_ptr(), n - 1, &mut n),
        BUFFER_TOO_SMALL
    );
    assert!(bytes.iter().all(|b| *b == 0x55));
    assert_eq!(get(PATH_PACKAGE, bytes.as_mut_ptr(), n, &mut n), OK);
    assert_eq!(&bytes[..n], plugin.package.to_str().unwrap().as_bytes());
    assert_eq!(bytes[n], 0x55);
    assert_eq!(get(99, ptr::null_mut(), 0, &mut n), INVALID);
    assert_eq!(n, 0);
    assert_eq!(get(PATH_DATA, ptr::null_mut(), 0, &mut n), IO_ERROR);
    assert_eq!(get(PATH_PACKAGE, ptr::null_mut(), 2, &mut n), INVALID);
    assert_eq!(
        get(PATH_PACKAGE, ptr::null_mut(), 0, ptr::null_mut()),
        INVALID
    );
}

#[test]
fn settings_calls_do_not_cross_contexts() {
    let root = std::env::temp_dir().join(format!("vicki-host-{}-settings", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let make = |name: &str| Context::new(&root.join(name), Some(root.clone()));
    let (a, b) = (make("first.dll"), make("second.dll"));
    let (left, right) = (a.table(), b.table());
    let key = b"enabled";
    let get = |host: &HostV1, bytes: &mut [u8], n| unsafe {
        (SETTINGS.get)(
            host.context,
            key.as_ptr(),
            key.len(),
            bytes.as_mut_ptr(),
            bytes.len(),
            n,
        )
    };
    let set = |host: &HostV1, value: &[u8]| unsafe {
        (SETTINGS.set)(
            host.context,
            key.as_ptr(),
            key.len(),
            value.as_ptr(),
            value.len(),
        )
    };
    let mut bytes = [0; 5];
    let mut n = 0;
    assert_eq!(get(&left, &mut bytes, &mut n), UNAVAILABLE);
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    assert_eq!(set(&left, b"false"), OK);
    assert_eq!(get(&right, &mut bytes, &mut n), UNAVAILABLE);
    assert_eq!(set(&right, b"true"), OK);
    assert_eq!(set(&left, b"{"), INVALID);
    assert_eq!(get(&left, &mut bytes[..4], &mut n), BUFFER_TOO_SMALL);
    assert_eq!(n, 5);
    assert_eq!(get(&left, &mut bytes, &mut n), OK);
    assert_eq!(&bytes, b"false");
    assert_eq!(get(&right, &mut bytes, &mut n), OK);
    assert_eq!(&bytes[..n], b"true");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn logs_are_bounded_per_plugin() {
    let (a, b) = (plugin("one.dll"), plugin("two.dll"));
    let a_table = a.table();
    let host = unsafe { Host::from_raw(&a_table) }.unwrap();
    assert_eq!(host.log(LOG_WARN, "bad\nline"), INVALID);
    assert_eq!(host.log(LOG_INFO, &"x".repeat(4097)), LIMIT);
    assert_eq!(host.log(99, "unknown"), INVALID);
    assert_eq!(
        unsafe { log_utf8(a_table.context, LOG_INFO, [0xff].as_ptr(), 1) },
        INVALID
    );
    for _ in 0..32 {
        assert_eq!(host.log(LOG_INFO, "example"), OK);
    }
    assert_eq!(host.log(LOG_INFO, "example"), LIMIT);
    assert_eq!(
        unsafe { Host::from_raw(&b.table()) }
            .unwrap()
            .log(LOG_INFO, "example"),
        OK
    );
    a.logs.lock().unwrap().0 -= Duration::from_secs(2);
    assert_eq!(host.log(LOG_ERROR, "after window"), OK);
}

#[test]
fn subscriptions_are_scoped_and_callbacks_can_unsubscribe() {
    struct Counter {
        context: *mut c_void,
        token: AtomicU64,
        events: AtomicU32,
    }
    unsafe extern "system" fn tick(user: *mut c_void, event: u32) {
        let state = unsafe { &*user.cast::<Counter>() };
        state.events.fetch_or(event, SeqCst);
        unsafe { (lifecycle::TABLE.unsubscribe)(state.context, state.token.load(SeqCst)) };
    }
    let (a, b) = (plugin("a.dll"), plugin("b.dll"));
    let ctx = a.table().context;
    let state = Counter {
        context: ctx,
        token: AtomicU64::new(0),
        events: AtomicU32::new(0),
    };
    let sub = |mask, token| unsafe {
        (lifecycle::TABLE.subscribe)(
            ctx,
            mask,
            Some(tick),
            ptr::from_ref(&state).cast_mut().cast(),
            token,
        )
    };
    let mut token = 11;
    assert_eq!(sub(0, &mut token), INVALID);
    assert_eq!(token, 0);
    assert_eq!(sub(4, &mut token), INVALID);
    assert_eq!(sub(READY | SHUTDOWN, &mut token), OK);
    state.token.store(token, SeqCst);
    assert_eq!(
        unsafe { (lifecycle::TABLE.unsubscribe)(b.table().context, token) },
        UNAVAILABLE
    );
    a.events.dispatch(READY);
    assert_eq!(sub(READY, &mut token), UNAVAILABLE);
    a.events.dispatch(SHUTDOWN);
    assert_eq!(state.events.load(SeqCst), READY);
    assert_eq!(sub(SHUTDOWN, &mut token), UNAVAILABLE);
}

#[test]
fn declined_initialization_discards_subscriptions() {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn count(_: *mut c_void, _: u32) {
        CALLS.fetch_add(1, SeqCst);
    }
    unsafe extern "system" fn init(host: *const HostV1) -> bool {
        let mut token = 0;
        let code = unsafe {
            (lifecycle::TABLE.subscribe)(
                (*host).context,
                READY | SHUTDOWN,
                Some(count),
                ptr::null_mut(),
                &mut token,
            )
        };
        if code == OK {
            CALLS.fetch_add(1, SeqCst);
        }
        false
    }
    assert!(start(Path::new("decline.dll"), None, init).is_none());
    assert_eq!(CALLS.load(SeqCst), 1);
}

#[test]
#[ignore = "Load the compiled SDK examples only in an isolated test process"]
fn local_host_plugins() {
    let folder = PathBuf::from(std::env::var_os("VICKI_TEST_HOST_EXAMPLES").unwrap());
    let data = PathBuf::from(std::env::var_os("LARP_DATA_DIR").unwrap());
    assert!(data.is_absolute() && !data.exists());
    let mut providers = Vec::new();
    for name in ["c_sample.dll", "cpp_sample.dll", "rust_sample.dll"] {
        super::super::load_library(&folder.join(name), &mut providers).unwrap();
    }
    assert_eq!(ACTIVE.lock().unwrap().len(), 3);
    assert!(!data.exists());
    std::fs::create_dir(&data).unwrap();
    let disabled = Storage::new(data, "plugin-disabled.dll");
    disabled.set("enabled", "false").unwrap();
    super::super::load_library(&folder.join("disabled.dll"), &mut providers).unwrap();
    assert_eq!(super::super::text::provider_count(), 0);
    assert_eq!(ACTIVE.lock().unwrap().len(), 3);
    super::super::load_library(&folder.join("enabled.dll"), &mut providers).unwrap();
    assert_eq!(super::super::text::provider_count(), 1);
    let active = ACTIVE.lock().unwrap().clone();
    assert_eq!(active.len(), 4);

    ready(false);
    ready(false);

    shutdown();
    shutdown();
    for plugin in &active {
        assert_eq!(
            *plugin.messages.lock().unwrap(),
            ["sample initialized", "sample ready", "sample shutdown"]
        );
    }
    assert_eq!(disabled.get("enabled").unwrap(), "false");
    eprintln!(
        "C, C++ and Rust samples received both events once. Only the enabled provider registered."
    );
}

#[test]
fn subscription_limit_is_per_plugin_and_releases_slots() {
    unsafe extern "system" fn callback(_: *mut c_void, _: u32) {}
    let (a, b) = (plugin("full.dll"), plugin("other.dll"));
    let subscribe = |plugin: &Context, token| unsafe {
        (lifecycle::TABLE.subscribe)(
            plugin.table().context,
            READY,
            Some(callback),
            ptr::null_mut(),
            token,
        )
    };
    let mut token = 0;
    for _ in 0..32 {
        assert_eq!(subscribe(&a, &mut token), OK);
    }
    let last = token;
    assert_eq!(subscribe(&a, &mut token), LIMIT);
    assert_eq!(token, 0);
    assert_eq!(subscribe(&b, &mut token), OK);
    assert_eq!(
        unsafe { (lifecycle::TABLE.unsubscribe)(a.table().context, last) },
        OK
    );
    assert_eq!(subscribe(&a, &mut token), OK);
}

#[test]
fn unsubscribe_does_not_revoke_the_current_snapshot() {
    static PEER: AtomicU64 = AtomicU64::new(0);
    static EVENTS: AtomicU32 = AtomicU32::new(0);
    static REMOVED: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn remove(ctx: *mut c_void, _: u32) {
        if unsafe { (lifecycle::TABLE.unsubscribe)(ctx, PEER.load(SeqCst)) } == OK {
            REMOVED.store(1, SeqCst);
        }
    }
    unsafe extern "system" fn record(_: *mut c_void, event: u32) {
        EVENTS.fetch_or(event, SeqCst);
    }
    let a = plugin("peer.dll");
    let ctx = a.table().context;
    let mut token = 0;
    unsafe {
        assert_eq!(
            (lifecycle::TABLE.subscribe)(ctx, READY, Some(remove), ctx, &mut token),
            OK
        );
        assert_eq!(
            (lifecycle::TABLE.subscribe)(ctx, READY | SHUTDOWN, Some(record), ctx, &mut token),
            OK
        );
    }
    PEER.store(token, SeqCst);
    a.events.dispatch(READY);
    a.events.dispatch(SHUTDOWN);
    assert_eq!(REMOVED.load(SeqCst), 1);
    assert_eq!(EVENTS.load(SeqCst), READY);
}

#[test]
fn stalled_shutdown_is_bounded() {
    const CHILD: &str = "VICKI_TEST_STALLED_LISTENER";
    if std::env::var_os(CHILD).is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "mods::host::tests::stalled_shutdown_is_bounded"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && output.contains("1 passed"),
            "{output}"
        );
        return;
    }
    static CALLS: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn stall(_: *mut c_void, _: u32) {
        CALLS.fetch_add(1, SeqCst);
        std::thread::sleep(Duration::from_secs(4));
    }
    let a = Box::leak(Box::new(plugin("stall.dll")));
    let mut token = 0;
    unsafe {
        assert_eq!(
            (lifecycle::TABLE.subscribe)(
                a.table().context,
                SHUTDOWN,
                Some(stall),
                ptr::null_mut(),
                &mut token
            ),
            OK
        );
    }
    ACTIVE.lock().unwrap().push(a);
    let before = Instant::now();
    shutdown();
    shutdown();
    assert_eq!(CALLS.load(SeqCst), 1);
    assert!(before.elapsed() < Duration::from_secs(2));
}

#[test]
fn station_service_checks_profile_owner_and_spans() {
    use larp_gpu::overlay::indicators::{Anchor, LIMIT as MAX};
    let core = plugin("vickimod_core.dll");
    let guest = plugin("vickimod_playground.asi");
    let host = core.table();
    let mut out = ptr::null();
    let name = b"world_indicators";
    let result = unsafe {
        (host.query)(host.context, name.as_ptr(), name.len(), ABI_VERSION, 16, &mut out)
    };
    if std::env::var("VICKI_WORLD_INDICATORS").as_deref() == Ok("1")
        && std::env::var("VICKIMOD_CORE_SAVE_PROFILE").as_deref() == Ok("7d")
    {
        assert_eq!(result, OK);
        assert_eq!(out, ptr::addr_of!(INDICATORS).cast());
    } else {
        assert_eq!(result, UNAVAILABLE);
        assert!(out.is_null());
    }
    assert_eq!(size_of::<Anchor>(), 16);
    assert_eq!(size_of::<Indicators>(), 16);
    let submit = |ctx, n| unsafe {
        (INDICATORS.submit)(ctx, ptr::null(), n, ptr::null(), 0)
    };
    assert_eq!(submit(guest.table().context, 0), UNAVAILABLE);
    assert_eq!(submit(host.context, MAX + 1), LIMIT);
    assert_eq!(submit(host.context, 1), INVALID);
    assert_eq!(submit(host.context, 0), OK);
}
