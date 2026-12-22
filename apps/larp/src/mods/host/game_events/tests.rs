use super::*;
use crate::mods::host::{ready, shutdown};

fn sample_plugins(installed: bool) {
    let folder = PathBuf::from(std::env::var_os("VODKA_TEST_HOST_EXAMPLES").unwrap());
    for name in ["c_tick.dll", "cpp_tick.dll", "rust_tick.dll"] {
        crate::mods::load_library(&folder.join(name), &mut Vec::new()).unwrap();
    }
    let plugins = ACTIVE.lock().unwrap().clone();
    assert_eq!(plugins.len(), 3);
    ready(installed);
    let count = || SCHEDULER.get().map_or(0, |s| s.listeners.load().len());
    assert_eq!(count(), if installed { 3 } else { 0 });
    for i in 1..=3 {
        assert_eq!(crate::hooks::synthetic_tick(i), i + 7);
    }
    assert_eq!(count(), 0);
    shutdown();
    for plugin in plugins {
        let messages = plugin.messages.lock().unwrap();
        if installed {
            assert_eq!(*messages, ["tick sample 1", "tick sample 2"]);
        } else {
            assert_eq!(*messages, ["tick sample unavailable"]);
        }
    }
    eprintln!("Verified C, C++ and Rust tick samples (tick installed = {installed})");
}

#[test]
#[ignore = "Run scripts/test_mod_host.py with freshly built SDK examples"]
fn local_tick_plugins() {
    sample_plugins(true)
}

#[test]
#[ignore = "Run scripts/test_mod_host.py with freshly built SDK examples"]
fn local_tick_unavailable() {
    sample_plugins(false)
}

// Each process has one registry and update thread, just like a game session.
fn child(name: &str) -> bool {
    const CHILD: &str = "VODKA_TEST_TICK_CHILD";
    if std::env::var_os(CHILD).is_some() {
        // A regression in callback reentry or the close barrier must fail
        // this isolated child instead of hanging the whole test suite.
        thread::spawn(|| {
            thread::sleep(Duration::from_secs(10));
            std::process::exit(1);
        });
        return true;
    }
    let full = format!("{}::{name}", module_path!().split_once("::").unwrap().1);
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &full])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && report.contains("1 passed"),
        "{report}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

fn plugin(name: &str) -> &'static Context {
    Box::leak(Box::new(Context::new(
        &std::env::temp_dir().join(name),
        None,
    )))
}

fn subscribe_tick(plugin: &Context, callback: GameEventCallback) -> u64 {
    let mut token = 0;
    let ctx = plugin.table().context;
    assert_eq!(
        unsafe { (TABLE.subscribe)(ctx, TICK, Some(callback), ctx, &mut token) },
        OK
    );
    assert_ne!(token, 0);
    token
}

unsafe extern "system" fn noop(_: *mut c_void, _: *const GameEventV1) {}

#[test]
fn contract_and_capacity() {
    if !child("contract_and_capacity") {
        return;
    }
    let (a, b, c) = (plugin("a.dll"), plugin("b.dll"), plugin("c.dll"));
    let raw = a.table();
    let host = unsafe { Host::from_raw(&raw) }.unwrap();
    assert!(matches!(host.game_events(), Err(UNAVAILABLE)));
    publish(&[a, b, c]);
    let service = host.game_events().unwrap();
    assert_eq!(service.capabilities, TICK);
    assert_eq!(service.reserved, 0);
    let ctx = host.context();
    let mut token = 9;
    for (mask, callback, status) in [
        (0, Some(noop as GameEventCallback), INVALID),
        (4, Some(noop), INVALID),
        (TICK, None, INVALID),
        (SLOT, Some(noop), UNAVAILABLE),
        (SLOT | TICK, Some(noop), UNAVAILABLE),
    ] {
        assert_eq!(
            unsafe { (service.subscribe)(ctx, mask, callback, ctx, &mut token) },
            status
        );
        assert_eq!(token, 0);
    }
    let add = |p: &Context, token| unsafe {
        (service.subscribe)(p.table().context, TICK, Some(noop), ctx, token)
    };
    assert_eq!(add(a, ptr::null_mut()), INVALID);
    assert_eq!(add(plugin("declined.dll"), &mut token), UNAVAILABLE);
    let first = subscribe_tick(a, noop);
    assert_eq!(
        unsafe { (service.unsubscribe)(b.table().context, first) },
        UNAVAILABLE
    );
    assert_eq!(
        unsafe { (lifecycle::TABLE.unsubscribe)(ctx, first) },
        UNAVAILABLE
    );
    for _ in 1..32 {
        subscribe_tick(a, noop);
    }
    assert_eq!(add(a, &mut token), LIMIT);
    for _ in 0..32 {
        subscribe_tick(b, noop);
    }
    assert_eq!(add(c, &mut token), LIMIT);
    assert_eq!(unsafe { (service.unsubscribe)(ctx, first) }, OK);
    assert_eq!(unsafe { (service.unsubscribe)(ctx, first) }, UNAVAILABLE);
    assert_eq!(add(c, &mut token), OK);
    close();
    assert_eq!(add(c, &mut token), UNAVAILABLE);
    assert_eq!(token, 0);
    assert!(matches!(host.game_events(), Err(UNAVAILABLE)));
}

#[test]
fn update_snapshot_and_order() {
    if !child("update_snapshot_and_order") {
        return;
    }
    static RECORD: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());
    static PEER: AtomicU64 = AtomicU64::new(0);
    static NESTED: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn record(user: *mut c_void, raw: *const GameEventV1) {
        let ctx = unsafe { context(user) }.unwrap();
        let event = unsafe { GameEventV1::from_raw(raw) }.unwrap();
        let valid = event.kind == TICK
            && event.generation == 0
            && event.scope == 0
            && event.slot_state == 0
            && event.reserved == 0
            && event.slot == [0; 8];
        RECORD
            .lock()
            .unwrap()
            .push((if valid { event.sequence } else { 0 }, ctx.id.clone()));
    }
    unsafe extern "system" fn edit(user: *mut c_void, raw: *const GameEventV1) {
        let seq = unsafe { (*raw).sequence };
        RECORD.lock().unwrap().push((seq, "edit".into()));
        if seq == 1 {
            unsafe { (TABLE.unsubscribe)(user, PEER.load(Relaxed)) };
            update(|| NESTED.fetch_add(1, Relaxed));
        }
    }
    let (a, b) = (plugin("a.dll"), plugin("b.dll"));
    publish(&[a, b]);
    subscribe_tick(b, record);
    subscribe_tick(a, edit);
    PEER.store(subscribe_tick(a, record), Relaxed);
    assert_eq!(update(|| 11), 11);
    assert!(RECORD.lock().unwrap().is_empty());
    start();
    let returned = update(|| {
        RECORD.lock().unwrap().push((0, "original".into()));
        update(|| 73)
    });
    assert_eq!(returned, 73);
    update(|| ());
    assert_eq!(NESTED.load(Relaxed), 1);
    assert_eq!(
        *RECORD.lock().unwrap(),
        [
            (0, "original".into()),
            (1, "edit".into()),
            (1, "plugin-a.dll".into()),
            (1, "plugin-b.dll".into()),
            (2, "edit".into()),
            (2, "plugin-b.dll".into())
        ]
    );
    assert_eq!(thread::spawn(|| update(|| 42)).join().unwrap(), 42);
    assert!(!available(a));
    update(|| ());
    assert_eq!(RECORD.lock().unwrap().len(), 6);
}

#[test]
fn closing_during_callback_skips_busy_plugin() {
    if !child("closing_during_callback_skips_busy_plugin") {
        return;
    }
    static ENTER: std::sync::Barrier = std::sync::Barrier::new(2);
    static LEAVE: std::sync::Barrier = std::sync::Barrier::new(2);
    static DELIVERED: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn hold(_: *mut c_void, _: *const GameEventV1) {
        ENTER.wait();
        LEAVE.wait();
    }
    unsafe extern "system" fn peer(_: *mut c_void, _: *const GameEventV1) {
        DELIVERED.fetch_add(10, Relaxed);
    }
    unsafe extern "system" fn exited(user: *mut c_void, _: u32) {
        DELIVERED.fetch_add(if user.is_null() { 1 } else { 100 }, Relaxed);
    }
    let (a, b) = (plugin("busy.dll"), plugin("other.dll"));
    ACTIVE.lock().unwrap().extend([a, b]);
    for (p, user) in [(a, a.table().context), (b, ptr::null_mut())] {
        let mut token = 0;
        assert_eq!(
            unsafe {
                (lifecycle::TABLE.subscribe)(
                    p.table().context,
                    SHUTDOWN,
                    Some(exited),
                    user,
                    &mut token,
                )
            },
            OK
        );
    }
    ready(true);
    subscribe_tick(a, hold);
    subscribe_tick(b, peer);
    let worker = thread::spawn(|| update(|| 23));
    ENTER.wait();
    shutdown();
    LEAVE.wait();
    assert_eq!(worker.join().unwrap(), 23);
    assert_eq!(DELIVERED.load(Relaxed), 1);
}

#[test]
fn reentrant_exit_does_not_deadlock_or_resume_ticks() {
    if !child("reentrant_exit_does_not_deadlock_or_resume_ticks") {
        return;
    }
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn exit_now(_: *mut c_void, _: *const GameEventV1) {
        CALLS.fetch_add(1, Relaxed);
        shutdown();
    }
    let a = plugin("exit.dll");
    ACTIVE.lock().unwrap().push(a);
    ready(true);
    subscribe_tick(a, exit_now);
    subscribe_tick(a, exit_now);
    let start = Instant::now();
    assert_eq!(update(|| 1), 1);
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(update(|| 2), 2);
    assert_eq!(CALLS.load(Relaxed), 1);
    assert!(!available(a));
}

#[test]
fn first_update_binds_even_without_listeners() {
    if !child("first_update_binds_even_without_listeners") {
        return;
    }
    let a = plugin("late.dll");
    publish(&[a]);
    start();
    assert_eq!(update(|| 10), 10);
    let events = SCHEDULER.get().unwrap();
    assert_eq!(events.sequence.load(Relaxed), 0);
    subscribe_tick(a, noop);
    assert_eq!(thread::spawn(|| update(|| 11)).join().unwrap(), 11);
    assert!(!available(a));
    assert_eq!(events.sequence.load(Relaxed), 0);
}

#[test]
fn concurrent_edits_keep_every_listener() {
    if !child("concurrent_edits_keep_every_listener") {
        return;
    }
    let a = plugin("edit.dll");
    publish(&[a]);
    start();
    let workers: Vec<_> = (0..8)
        .map(|_| thread::spawn(move || (0..4).map(|_| subscribe_tick(a, noop)).collect::<Vec<_>>()))
        .collect();
    let mut tokens: Vec<_> = workers
        .into_iter()
        .flat_map(|w| w.join().unwrap())
        .collect();
    tokens.sort_unstable();
    tokens.dedup();
    assert_eq!(tokens.len(), PER_PLUGIN);
    for token in tokens {
        assert_eq!(unsafe { (TABLE.unsubscribe)(a.table().context, token) }, OK);
    }
    assert!(SCHEDULER.get().unwrap().listeners.load().is_empty());
}
