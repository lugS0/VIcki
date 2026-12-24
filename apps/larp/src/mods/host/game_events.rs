//! Read-only observations after the title update. The load order and plugin
//! contexts live for the process. Only edits allocate new listener lists.
mod saves;
mod slots;
mod state;
#[cfg(test)]
mod tests;

use super::*;
use arc_swap::ArcSwap;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*},
};
use std::thread;

const TABLE: GameEventsV1 = GameEventsV1 {
    size: size_of::<GameEventsV1>() as u32,
    abi_version: ABI_VERSION,
    capabilities: TICK,
    reserved: 0,
    subscribe,
    unsubscribe,
};

const PER_PLUGIN: usize = 32;
const TOTAL: usize = 64;
// The update thread invokes one listener at a time. Low bits are zero when
// idle or the admitted plugin's one-based index. Closing preserves that index.
const CLOSED: usize = 1 << (usize::BITS - 1);
static SCHEDULER: OnceLock<Scheduler> = OnceLock::new();

#[derive(Clone)]
struct Listener {
    plugin: usize,
    token: u64,
    callback: GameEventCallback,
    user: *mut c_void,
    ticks: bool,
    // Shared across listener-list snapshots. A new token gets its own replay.
    slot_seen: Option<Arc<AtomicU64>>,
    saves: Option<Arc<saves::Cursor>>,
}

// SAFETY: the subscriber guarantees thread-safe, process-lifetime code and
// user data. Readers only copy the pointer, the host never dereferences it.
unsafe impl Send for Listener {}
unsafe impl Sync for Listener {}

struct Plugin {
    context: &'static Context,
    slow_reported: AtomicBool,
}

struct Scheduler {
    table: GameEventsV1,
    slots: Option<slots::Reader>,
    plugins: Vec<Plugin>,
    listeners: ArcSwap<Vec<Listener>>,
    running: AtomicBool,
    subscribed: AtomicBool,
    bound: AtomicBool,
    sequence: AtomicU64,
    state: state::Clock,
    admission: AtomicUsize,
}

impl Scheduler {
    fn new(active: &[&'static Context], slots: Option<slots::Reader>) -> Self {
        Self {
            table: GameEventsV1 {
                capabilities: if slots.is_some() {
                    TICK | SLOT
                } else if larp_hle::modules::xgamesave::slot_trace::events_enabled() {
                    TICK | saves::MASK
                } else {
                    TICK
                },
                ..TABLE
            },
            slots,
            plugins: active
                .iter()
                .map(|context| Plugin {
                    context,
                    slow_reported: AtomicBool::new(false),
                })
                .collect(),
            listeners: ArcSwap::from_pointee(Vec::new()),
            running: AtomicBool::new(false),
            subscribed: AtomicBool::new(false),
            bound: AtomicBool::new(false),
            sequence: AtomicU64::new(0),
            state: state::Clock::new(),
            admission: AtomicUsize::new(0),
        }
    }

    fn index(&self, context: &Context) -> Result<usize, i32> {
        if self.admission.load(Acquire) & CLOSED != 0 {
            return Err(UNAVAILABLE);
        }
        self.plugins
            .iter()
            .position(|p| ptr::eq(p.context, context))
            .ok_or(UNAVAILABLE)
    }

    // Retry only on competing edits. The update thread never needs to wait
    // for a writer, including during a callback that edits its own subscription.
    fn edit(
        &self,
        plugin: &Context,
        change: impl Fn(&mut Vec<Listener>, usize) -> Result<(), i32>,
    ) -> Result<(), i32> {
        loop {
            let index = self.index(plugin)?;
            let current = self.listeners.load();
            let mut next = (**current).clone();
            change(&mut next, index)?;
            let old = self.listeners.compare_and_swap(&*current, Arc::new(next));
            if Arc::ptr_eq(&old, &current) {
                return Ok(());
            }
        }
    }

    fn close(&self) -> bool {
        self.admission.fetch_or(CLOSED, AcqRel) & CLOSED == 0
    }

    fn update<R>(&self, original: impl FnOnce() -> R) -> R {
        if !self.running.load(Acquire) || self.admission.load(Acquire) & CLOSED != 0 {
            return original();
        }
        // One scheduler per process. The first outer call claims the update
        // thread even if no plugin is listening yet. The idle path needs no
        // thread handle, listener snapshot, timing or sequence increment.
        #[derive(Clone, Copy)]
        enum Local {
            New,
            Idle,
            Updating,
        }
        thread_local! {
            static STATE: std::cell::Cell<Local> = const { std::cell::Cell::new(Local::New) };
        }
        match STATE.get() {
            Local::Updating => return original(),
            Local::New if self.bound.swap(true, AcqRel) => {
                if self.close() {
                    tracing::warn!("game events disabled after an update thread change");
                }
                return original();
            }
            _ => {}
        }
        STATE.set(Local::Updating);
        // A pure resource provider need not subscribe to game events.
        let observed = self.subscribed.load(Acquire) || crate::mods::assets::native_assets_pending();
        let result = original();
        if observed {
            let sequence = self.sequence.fetch_add(1, Relaxed) + 1;
            self.state.record(sequence);
            #[cfg(windows)]
            if self.admission.load(Acquire) & CLOSED == 0 {
                crate::mods::assets::native_assets_tick(sequence);
            }
            let snapshot = self.listeners.load();
            if !snapshot.is_empty() {
                self.dispatch(&snapshot, sequence);
            }
        }
        STATE.set(Local::Idle);
        result
    }

    fn dispatch(&self, snapshot: &[Listener], sequence: u64) {
        let mut event = GameEventV1 {
            size: size_of::<GameEventV1>() as u32,
            kind: TICK,
            sequence,
            generation: 0,
            scope: 0,
            slot_state: 0,
            reserved: 0,
            slot: [0; 8],
        };
        if self.table.capabilities & saves::MASK != 0 {
            self.dispatch_saves(snapshot, sequence);
        }
        // One immutable slot snapshot for both passes, even when a callback
        // starts another transition or changes subscriptions.
        if let Some(slots) = &self.slots {
            slots.fill(&mut event);
            event.kind = SLOT;
            self.deliver(snapshot, &event);
            event.kind = TICK;
        }
        self.deliver(snapshot, &event);
    }

    fn deliver(&self, snapshot: &[Listener], event: &GameEventV1) {
        for listener in snapshot {
            if event.kind == SLOT {
                let Some(seen) = &listener.slot_seen else {
                    continue;
                };
                if seen.swap(event.generation, Relaxed) == event.generation {
                    continue;
                }
            } else if !listener.ticks {
                continue;
            }
            if !self.invoke(listener, event) {
                break;
            }
        }
    }

    fn invoke(&self, listener: &Listener, event: &GameEventV1) -> bool {
        // Either claim this callback before close, or skip the rest of
        // the batch. No separate check-then-call window at shutdown.
        if self
            .admission
            .compare_exchange(0, listener.plugin + 1, AcqRel, Acquire)
            .is_err()
        {
            return false;
        }
        let before = Instant::now();
        // SAFETY: the module is resident, event lives through this call
        // and user was supplied by this listener for the process lifetime.
        unsafe { (listener.callback)(listener.user, event) };
        self.admission.fetch_and(CLOSED, Release);
        let elapsed = before.elapsed();
        let plugin = &self.plugins[listener.plugin];
        if elapsed >= Duration::from_millis(2) && !plugin.slow_reported.swap(true, Relaxed) {
            tracing::warn!(plugin = %plugin.context.id, elapsed_us = elapsed.as_micros() as u64,
                    "slow game event callback (reported once per plugin)");
        }
        true
    }
}

pub(super) fn publish(active: &[&'static Context]) {
    // No supported build supplies an authoritative transition source yet.
    // Storage diagnostics and the weather clock must never enable SLOT.
    SCHEDULER.get_or_init(|| Scheduler::new(active, None));
}

pub(super) fn start() {
    if let Some(events) = SCHEDULER.get() {
        events.running.store(true, Release);
    }
}

pub(super) fn service(plugin: &Context) -> Option<&'static GameEventsV1> {
    let events = SCHEDULER.get()?;
    events.index(plugin).ok()?;
    Some(&events.table)
}

pub(super) fn game_state(
    plugin: &Context,
    major: u32,
    min_size: u32,
) -> Result<&'static GameStateV1, i32> {
    let events = SCHEDULER.get().ok_or(UNAVAILABLE)?;
    events.index(plugin)?;
    if major != ABI_VERSION || min_size > state::TABLE.size {
        return Err(INCOMPATIBLE);
    }
    events.state.enable();
    events.subscribed.store(true, Release);
    Ok(&state::TABLE)
}

pub(crate) fn update<R>(original: impl FnOnce() -> R) -> R {
    match SCHEDULER.get() {
        Some(events) => events.update(original),
        None => original(),
    }
}

pub(super) fn close() {
    if let Some(events) = SCHEDULER.get() {
        events.close();
    }
}

// Called only by the shutdown worker after close. No new listeners can enter.
// Reserve time for other plugins even if this one is blocked or exiting itself.
pub(super) fn can_notify(plugin: &Context, deadline: Instant) -> bool {
    let Some(events) = SCHEDULER.get() else {
        return true;
    };
    let until = deadline.min(Instant::now() + Duration::from_millis(50));
    loop {
        if Instant::now() >= until {
            return false;
        }
        let busy = events.admission.load(Acquire) & !CLOSED;
        if busy == 0 || !ptr::eq(events.plugins[busy - 1].context, plugin) {
            return true;
        }
        thread::sleep(Duration::from_millis(1));
    }
}

unsafe extern "system" fn subscribe(
    raw: *mut c_void,
    mask: u32,
    callback: Option<GameEventCallback>,
    user: *mut c_void,
    token: *mut u64,
) -> i32 {
    status(|| {
        if token.is_null() {
            return Err(INVALID);
        }
        unsafe { token.write(0) };
        let plugin = unsafe { context(raw)? };
        let callback = callback.ok_or(INVALID)?;
        if mask == 0 || mask & !(TICK | SLOT | saves::MASK) != 0 {
            return Err(INVALID);
        }
        let events = SCHEDULER.get().ok_or(UNAVAILABLE)?;
        if mask & !events.table.capabilities != 0 {
            return Err(UNAVAILABLE);
        }
        let id = next_token()?;
        let slot_seen = (mask & SLOT != 0).then(|| Arc::new(AtomicU64::new(0)));
        events.edit(plugin, |list, index| {
            let end = list.partition_point(|item| item.plugin <= index);
            let first = list.partition_point(|item| item.plugin < index);
            if list.len() >= TOTAL || end - first >= PER_PLUGIN {
                return Err(LIMIT);
            }
            list.insert(
                end,
                Listener {
                    plugin: index,
                    token: id,
                    callback,
                    user,
                    ticks: mask & TICK != 0,
                    slot_seen: slot_seen.clone(),
                    saves: saves::Cursor::subscribe(mask),
                },
            );
            Ok(())
        })?;
        unsafe { token.write(id) };
        // Keep observing after the first listener to preserve sequence and
        // thread identity across gaps between subscriptions.
        events.subscribed.store(true, Release);
        Ok(())
    })
}

unsafe extern "system" fn unsubscribe(raw: *mut c_void, token: u64) -> i32 {
    status(|| {
        let plugin = unsafe { context(raw)? };
        SCHEDULER
            .get()
            .ok_or(UNAVAILABLE)?
            .edit(plugin, |list, index| {
                let found = list
                    .iter()
                    .position(|item| item.plugin == index && item.token == token)
                    .ok_or(UNAVAILABLE)?;
                list.remove(found);
                Ok(())
            })
    })
}
