//! A subscription is scoped to its plugin. Take a snapshot before calling
//! foreign code so the callback can subscribe or unsubscribe without deadlock.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) static TABLE: LifecycleV1 = LifecycleV1 {
    size: size_of::<LifecycleV1>() as u32,
    abi_version: ABI_VERSION,
    subscribe,
    unsubscribe,
};

#[derive(Clone, Copy)]
struct Subscription {
    token: u64,
    events: u32,
    callback: EventCallback,
    user: *mut c_void,
}

// SAFETY: the v1 contract requires resident functions and callback data
// valid on the dispatch thread until process exit. The host never dereferences user.
unsafe impl Send for Subscription {}

#[derive(Default)]
struct State {
    delivered: u32,
    listeners: Vec<Subscription>,
}

#[derive(Default)]
pub(super) struct Events(Mutex<State>);

impl Events {
    pub(super) fn discard(&self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.delivered = READY | SHUTDOWN;
        state.listeners.clear();
    }

    pub(super) fn dispatch(&self, event: u32) {
        let listeners = {
            let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if state.delivered & (event | SHUTDOWN) != 0 {
                return;
            }
            state.delivered |= event;
            if event == SHUTDOWN {
                std::mem::take(&mut state.listeners)
            } else {
                state.listeners.clone()
            }
        };
        for listener in listeners {
            if listener.events & event != 0 {
                // SAFETY: the subscriber agreed to the process-lifetime contract.
                unsafe { (listener.callback)(listener.user, event) };
            }
        }
    }
}

unsafe extern "system" fn subscribe(
    raw: *mut c_void,
    events: u32,
    callback: Option<EventCallback>,
    user: *mut c_void,
    token: *mut u64,
) -> i32 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    status(|| {
        if token.is_null() {
            return Err(INVALID);
        }
        unsafe { token.write(0) };
        let callback = callback.ok_or(INVALID)?;
        if events == 0 || events & !(READY | SHUTDOWN) != 0 {
            return Err(INVALID);
        }
        let plugin = unsafe { context(raw)? };
        let mut state = plugin.events.0.lock().map_err(|_| IO_ERROR)?;
        if state.delivered & (events | SHUTDOWN) != 0 {
            return Err(UNAVAILABLE);
        }
        if state.listeners.len() >= 32 {
            return Err(LIMIT);
        }
        let id = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| LIMIT)?;
        state.listeners.push(Subscription {
            token: id,
            events,
            callback,
            user,
        });
        unsafe { token.write(id) };
        Ok(())
    })
}

unsafe extern "system" fn unsubscribe(raw: *mut c_void, token: u64) -> i32 {
    status(|| {
        let plugin = unsafe { context(raw)? };
        let mut state = plugin.events.0.lock().map_err(|_| IO_ERROR)?;
        let slot = state
            .listeners
            .iter()
            .position(|entry| entry.token == token)
            .ok_or(UNAVAILABLE)?;
        state.listeners.remove(slot);
        Ok(())
    })
}
