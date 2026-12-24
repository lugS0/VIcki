use super::*;
use crate::mods::host::{ready, shutdown};

fn sample_plugins(installed: bool) {
    let folder = PathBuf::from(std::env::var_os("VICKI_TEST_HOST_EXAMPLES").unwrap());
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
    const CHILD: &str = "VICKI_TEST_TICK_CHILD";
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
        .env(
            "VICKI_EXPERIMENTAL_SAVE_EVENTS",
            if name.starts_with("experimental_") {
                "1"
            } else {
                "0"
            },
        )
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
fn polling_without_listener_and_shared_tick_sequence() {
    if !child("polling_without_listener_and_shared_tick_sequence") {
        return;
    }
    let (a, b) = (plugin("state-a.dll"), plugin("state-b.dll"));
    let raw = a.table();
    let host = unsafe { Host::from_raw(&raw) }.unwrap();
    assert!(matches!(host.game_state(), Err(UNAVAILABLE)));
    publish(&[a, b]);
    assert!(matches!(game_state(a, 2, 16), Err(INCOMPATIBLE)));
    assert!(matches!(game_state(a, 1, 17), Err(INCOMPATIBLE)));
    assert!(!SCHEDULER.get().unwrap().subscribed.load(Acquire));

    let state = host.game_state().unwrap();
    let mut out = GameStateSnapshotV1::default();
    let size = size_of::<GameStateSnapshotV1>() as u32;
    let read = |ctx, out, cap| unsafe { (state.read)(ctx, out, cap) };
    assert_eq!(read(host.context(), &mut out, size), UNAVAILABLE);
    assert_eq!(read(host.context(), ptr::null_mut(), size), INVALID);
    assert_eq!(read(host.context(), &mut out, size - 1), BUFFER_TOO_SMALL);
    start();
    assert_eq!(update(|| update(|| 42)), 42);
    assert_eq!(read(host.context(), &mut out, size), OK);
    assert_eq!((out.size, out.sequence, out.flags), (size, 1, STATE_FRESH));
    assert_eq!(read(b.table().context, &mut out, size), OK);
    assert_eq!(out.sequence, 1);
    assert_eq!(
        read(plugin("declined.dll").table().context, &mut out, size),
        UNAVAILABLE
    );
    static OBSERVED: AtomicU64 = AtomicU64::new(0);
    unsafe extern "system" fn compare(ctx: *mut c_void, event: *const GameEventV1) {
        let mut snapshot = GameStateSnapshotV1::default();
        let size = size_of::<GameStateSnapshotV1>() as u32;
        if unsafe { (state::TABLE.read)(ctx, &mut snapshot, size) } == OK
            && snapshot.sequence == unsafe { (*event).sequence }
        {
            OBSERVED.store(snapshot.sequence, Release);
        }
    }
    subscribe_tick(a, compare);
    update(|| ());
    assert_eq!(OBSERVED.load(Acquire), 2);
    close();
    assert_eq!(read(host.context(), &mut out, size), UNAVAILABLE);
    assert_eq!(out, GameStateSnapshotV1::default());
    assert!(matches!(host.game_state(), Err(UNAVAILABLE)));
}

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
        (32, Some(noop), INVALID),
        (SAVE_DELETED, Some(noop), UNAVAILABLE),
        (LOAD_OBSERVED, Some(noop), UNAVAILABLE),
        (TICK | SAVE_COMMITTED, Some(noop), UNAVAILABLE),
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
    assert!(super::service(a).is_none());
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
    assert!(super::service(a).is_none());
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
    assert!(super::service(a).is_none());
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

#[test]
fn scoped_snapshots_replay_per_token_before_ticks_and_coalesce_while_paused() {
    if !child("scoped_snapshots_replay_per_token_before_ticks_and_coalesce_while_paused") {
        return;
    }
    #[derive(Debug, PartialEq)]
    struct Seen(usize, u32, u64, u64, u64, u32, [u8; 8]);
    static LOG: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
    unsafe extern "system" fn record(user: *mut c_void, event: *const GameEventV1) {
        let e = unsafe { &*event };
        LOG.lock().unwrap().push(Seen(
            user as usize,
            e.kind,
            e.sequence,
            e.generation,
            e.scope,
            e.slot_state,
            e.slot,
        ));
    }
    let (a, b) = (plugin("a.dll"), plugin("b.dll"));
    let (mut source, reader) = slots::source::Source::new();
    SCHEDULER.get_or_init(|| Scheduler::new(&[a, b], Some(reader)));
    let raw = a.table();
    let api = unsafe { Host::from_raw(&raw) }
        .unwrap()
        .game_events()
        .unwrap();
    assert_eq!(api.capabilities, SLOT | TICK);
    let add = |plugin: &Context, id: usize, mask| {
        let mut token = 0;
        assert_eq!(
            unsafe {
                (api.subscribe)(
                    plugin.table().context,
                    mask,
                    Some(record),
                    id as *mut c_void,
                    &mut token,
                )
            },
            OK
        );
        token
    };
    let next = || {
        update(|| ());
        std::mem::take(&mut *LOG.lock().unwrap())
    };
    add(b, 3, TICK | SLOT);
    add(a, 1, TICK);
    add(a, 2, SLOT);
    start();
    let unknown = |id, kind, seq, generation| Seen(id, kind, seq, generation, 0, 0, [0; 8]);
    assert_eq!(
        next(),
        [
            unknown(2, SLOT, 1, 1),
            unknown(3, SLOT, 1, 1),
            unknown(1, TICK, 1, 1),
            unknown(3, TICK, 1, 1),
        ]
    );
    let load = source.begin(41, b"SARC0000").unwrap();
    assert_eq!(
        next(),
        [
            unknown(2, SLOT, 2, 2),
            unknown(3, SLOT, 2, 2),
            unknown(1, TICK, 2, 2),
            unknown(3, TICK, 2, 2),
        ]
    );
    source.finish(&load, Some((41, b"SARC0000")));
    let known = |id, kind, seq, generation| Seen(id, kind, seq, generation, 41, 1, *b"SARC0000");
    assert_eq!(
        next(),
        [
            known(2, SLOT, 3, 3),
            known(3, SLOT, 3, 3),
            known(1, TICK, 3, 3),
            known(3, TICK, 3, 3),
        ]
    );
    let late = add(b, 4, SLOT);
    assert_eq!(
        next(),
        [
            known(4, SLOT, 4, 3),
            known(1, TICK, 4, 3),
            known(3, TICK, 4, 3)
        ]
    );
    assert_eq!(unsafe { (api.unsubscribe)(b.table().context, late) }, OK);
    assert_eq!(next(), [known(1, TICK, 5, 3), known(3, TICK, 5, 3)]);
    // Reload, then A -> B -> A without updates. Never replay intermediate worlds.
    for name in [b"SARC0000", b"SARC0001", b"SARC0000"] {
        let attempt = source.begin(41, name).unwrap();
        source.finish(&attempt, Some((41, name)));
    }
    assert_eq!(
        next(),
        [
            known(2, SLOT, 6, 9),
            known(3, SLOT, 6, 9),
            known(1, TICK, 6, 9),
            known(3, TICK, 6, 9),
        ]
    );
    source.invalidate();
    close();
    assert!(next().is_empty());
}

#[test]
fn slot_callback_changes_are_deferred_until_next_update() {
    if !child("slot_callback_changes_are_deferred_until_next_update") {
        return;
    }
    static SOURCE: Mutex<Option<slots::source::Source>> = Mutex::new(None);
    static TOKEN: AtomicU64 = AtomicU64::new(0);
    static LOG: Mutex<Vec<(u32, u64)>> = Mutex::new(Vec::new());
    unsafe extern "system" fn edit(user: *mut c_void, raw: *const GameEventV1) {
        let event = unsafe { &*raw };
        LOG.lock().unwrap().push((event.kind, event.generation));
        if event.kind == SLOT && event.sequence == 1 {
            SOURCE.lock().unwrap().as_mut().unwrap().invalidate();
            unsafe { (TABLE.unsubscribe)(user, TOKEN.load(Relaxed)) };
        }
    }
    let a = plugin("a.dll");
    let (source, reader) = slots::source::Source::new();
    *SOURCE.lock().unwrap() = Some(source);
    SCHEDULER.get_or_init(|| Scheduler::new(&[a], Some(reader)));
    let ctx = a.table().context;
    let mut token = 0;
    assert_eq!(
        unsafe { (TABLE.subscribe)(ctx, SLOT, Some(edit), ctx, &mut token) },
        OK
    );
    TOKEN.store(subscribe_tick(a, edit), Relaxed);
    start();
    update(|| ());
    update(|| ());
    assert_eq!(*LOG.lock().unwrap(), [(SLOT, 1), (TICK, 1), (SLOT, 2)]);
}

#[test]
fn experimental_clock_replays_unknown_and_defers_callback_changes() {
    if !child("experimental_clock_replays_unknown_and_defers_callback_changes") {
        return;
    }
    use larp_hle::modules::xgamesave::slot_trace::{self, Clock};
    static LOG: Mutex<Vec<(u32, u64, u64, u64, u32, [u8; 8])>> = Mutex::new(Vec::new());
    unsafe extern "system" fn record(_: *mut c_void, raw: *const GameEventV1) {
        let e = unsafe { &*raw };
        LOG.lock().unwrap().push((
            e.kind,
            e.sequence,
            e.generation,
            e.scope,
            e.slot_state,
            e.slot,
        ));
        if e.kind == LOAD_OBSERVED && e.sequence == 1 {
            // Reenter the real producer. Its lock must be released and the
            // change cannot leak into the current update.
            slot_trace::clock(Clock::BeforeLoad);
        }
    }
    let a = plugin("observations.dll");
    publish(&[a]);
    let api = service(a).unwrap();
    assert_eq!(
        api.capabilities,
        TICK | LOAD_OBSERVED | SAVE_COMMITTED | SAVE_DELETED
    );
    let mut token = 0;
    let ctx = a.table().context;
    let add =
        |mask, token| unsafe { (api.subscribe)(ctx, mask, Some(record), ptr::null_mut(), token) };
    assert_eq!(add(SLOT | SAVE_COMMITTED, &mut token), UNAVAILABLE);
    assert_eq!(token, 0);
    assert_eq!(add(TICK | LOAD_OBSERVED | SAVE_COMMITTED, &mut token), OK);
    start();
    for i in 1..=3 {
        assert_eq!(crate::hooks::synthetic_tick(i), i + 7);
    }
    let unknown = |kind, seq, generation| (kind, seq, generation, 0, SLOT_UNKNOWN, [0; 8]);
    assert_eq!(
        *LOG.lock().unwrap(),
        [
            unknown(LOAD_OBSERVED, 1, 1),
            unknown(TICK, 1, 0),
            unknown(LOAD_OBSERVED, 2, 2),
            unknown(TICK, 2, 0),
            unknown(TICK, 3, 0),
        ]
    );
    assert_eq!(unsafe { (api.unsubscribe)(ctx, token) }, OK);
    slot_trace::clock(Clock::BeforeLoad);
    slot_trace::clock(Clock::BeforeLoad);
    assert_eq!(add(LOAD_OBSERVED, &mut token), OK);
    update(|| ());
    assert_eq!(
        LOG.lock().unwrap().last(),
        Some(&unknown(LOAD_OBSERVED, 4, 4))
    );
    close();
    slot_trace::clock(Clock::BeforeLoad);
    update(|| ());
    assert_eq!(LOG.lock().unwrap().len(), 6);
}

#[test]
fn experimental_saves_are_ordered_per_commit_and_never_replay() {
    if !child("experimental_saves_are_ordered_per_commit_and_never_replay") {
        return;
    }
    use larp_hle::modules::xgamesave::slot_trace::{Slot, events::History};
    #[derive(Debug, PartialEq)]
    struct Seen(usize, u32, u64, u64, u64, u32, [u8; 8]);
    static LOG: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
    unsafe extern "system" fn record(user: *mut c_void, raw: *const GameEventV1) {
        let e = unsafe { &*raw };
        LOG.lock().unwrap().push(Seen(
            user as usize,
            e.kind,
            e.sequence,
            e.generation,
            e.scope,
            e.slot_state,
            e.slot,
        ));
    }
    let (a, b) = (plugin("a.dll"), plugin("b.dll"));
    publish(&[a, b]);
    let scheduler = SCHEDULER.get().unwrap();
    let add = |plugin: &Context, id: usize, mask| {
        let mut token = 0;
        assert_eq!(
            unsafe {
                (scheduler.table.subscribe)(
                    plugin.table().context,
                    mask,
                    Some(record),
                    id as *mut c_void,
                    &mut token,
                )
            },
            OK
        );
    };
    add(b, 3, SAVE_COMMITTED);
    add(b, 4, SAVE_DELETED);
    add(a, 1, LOAD_OBSERVED | SAVE_COMMITTED);
    add(a, 2, LOAD_OBSERVED);
    let src = Slot {
        scope: 1,
        name: *b"SARC0000",
    };
    let dst = Slot {
        scope: 1,
        name: *b"SARC0003",
    };
    let mut history = History::default();
    history.record(2, None, None);
    history.record(3, Some(src), None);
    history.record(3, Some(src), Some(dst));
    history.record(3, Some(src), Some(dst));
    let listeners = scheduler.listeners.load();
    let drain = |history: &History, first, seq| {
        scheduler.deliver_history(&listeners, seq, history, first);
        std::mem::take(&mut *LOG.lock().unwrap())
    };
    let load = |id, seq, generation| {
        Seen(
            id,
            LOAD_OBSERVED,
            seq,
            generation,
            1,
            SLOT_INFERRED,
            src.name,
        )
    };
    let clear =
        |id, seq, generation| Seen(id, LOAD_OBSERVED, seq, generation, 0, SLOT_UNKNOWN, [0; 8]);
    let save = |id, seq| Seen(id, SAVE_COMMITTED, seq, 3, 1, SLOT_COMMITTED, dst.name);
    assert_eq!(
        drain(&history, 1, 1),
        [
            clear(1, 1, 1),
            clear(2, 1, 1),
            clear(1, 1, 2),
            clear(2, 1, 2),
            load(1, 1, 3),
            load(2, 1, 3),
            save(1, 1),
            save(3, 1),
            save(1, 1),
            save(3, 1)
        ]
    );
    assert!(drain(&history, 1, 2).is_empty());
    // An overflowing consumer recovers only the load. The newest
    // destination is historical and must never be replayed as a write.
    for _ in 0..40 {
        history.record(3, Some(src), Some(dst));
    }
    assert_eq!(
        drain(&history, 6, 3),
        [
            load(1, 3, 3),
            load(2, 3, 3),
            Seen(4, SAVE_DELETED, 3, 3, 0, SLOT_UNKNOWN, [0; 8])
        ]
    );
    let next = history.last() + 1;
    history.record(3, Some(src), Some(dst));
    assert_eq!(drain(&history, next, 4), [save(1, 4), save(3, 4)]);
    let other = Slot { scope: 2, ..dst };
    history.record(4, None, Some(other));
    assert_eq!(
        drain(&history, next + 1, 5),
        [
            clear(1, 5, 4),
            clear(2, 5, 4),
            Seen(1, SAVE_COMMITTED, 5, 4, 2, SLOT_COMMITTED, other.name),
            Seen(3, SAVE_COMMITTED, 5, 4, 2, SLOT_COMMITTED, other.name),
        ]
    );
    let next = history.last() + 1;
    history.deleted(4, None, other);
    history.record(4, None, Some(other));
    assert_eq!(
        drain(&history, next, 6),
        [
            Seen(4, SAVE_DELETED, 6, 4, 2, SLOT_DELETED, other.name),
            Seen(1, SAVE_COMMITTED, 6, 4, 2, SLOT_COMMITTED, other.name),
            Seen(3, SAVE_COMMITTED, 6, 4, 2, SLOT_COMMITTED, other.name)
        ]
    );
    assert!(drain(&history, next, 7).is_empty());
}

#[test]
fn experimental_full_first_batch_preserves_all_new_writes() {
    if !child("experimental_full_first_batch_preserves_all_new_writes") {
        return;
    }
    use larp_hle::modules::xgamesave::slot_trace::{Slot, events::History};
    static WRITES: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn record(_: *mut c_void, raw: *const GameEventV1) {
        if unsafe { &*raw }.kind == SAVE_COMMITTED {
            WRITES.fetch_add(1, Relaxed);
        }
    }
    let a = plugin("saves.dll");
    publish(&[a]);
    let scheduler = SCHEDULER.get().unwrap();
    let mut token = 0;
    assert_eq!(
        unsafe {
            (scheduler.table.subscribe)(
                a.table().context,
                SAVE_COMMITTED,
                Some(record),
                ptr::null_mut(),
                &mut token,
            )
        },
        OK
    );
    let mut history = History::default();
    let destination = Slot {
        scope: 1,
        name: *b"SARC0015",
    };
    for _ in 0..32 {
        history.record(1, None, Some(destination));
    }
    assert_eq!(history.first(), 2);
    let listeners = scheduler.listeners.load();
    scheduler.deliver_history(&listeners, 1, &history, 2);
    assert_eq!(WRITES.load(Relaxed), 32);
}

#[test]
#[ignore = "Run scripts/test_mod_host.py with freshly built SDK examples"]
fn local_save_plugins() {
    use larp_hle::modules::xgamesave::slot_trace::{Slot, events::History};
    let folder = PathBuf::from(std::env::var_os("VICKI_TEST_HOST_EXAMPLES").unwrap());
    for name in ["c_saves.dll", "cpp_saves.dll"] {
        crate::mods::load_library(&folder.join(name), &mut Vec::new()).unwrap();
    }
    let plugins = ACTIVE.lock().unwrap().clone();
    assert_eq!(plugins.len(), 2);
    ready(true);
    let scheduler = SCHEDULER.get().unwrap();
    let listeners = scheduler.listeners.load();
    let enabled = std::env::var("VICKI_EXPERIMENTAL_SAVE_EVENTS").as_deref() == Ok("1");
    assert_eq!(listeners.len(), if enabled { 2 } else { 0 });
    let src = Slot {
        scope: 1,
        name: *b"SARC0000",
    };
    let dst = Slot {
        scope: 1,
        name: *b"SARC0003",
    };
    let mut history = History::default();
    history.record(2, None, None);
    history.record(3, Some(src), None);
    history.record(3, Some(src), Some(dst));
    history.deleted(3, Some(src), dst);
    scheduler.deliver_history(&listeners, 1, &history, 1);
    shutdown();
    for plugin in plugins {
        let messages = plugin.messages.lock().unwrap();
        if enabled {
            assert_eq!(
                *messages,
                [
                    "load unknown",
                    "load unknown",
                    "inferred SARC0000",
                    "committed SARC0003",
                    "deleted SARC0003"
                ]
            );
        } else {
            assert_eq!(*messages, ["save events unavailable"]);
        }
    }
}
