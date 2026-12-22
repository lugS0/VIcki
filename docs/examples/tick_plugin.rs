//! Listen for two completed game updates, then unsubscribe.
use std::{ffi::c_void, sync::OnceLock};
use vodka_mod_api::{GameEventV1, GameEventsV1, Host, HostV1, LOG_INFO, OK, READY, TICK};

// READY finishes before the update thread starts.
static SUBSCRIPTION: OnceLock<(&GameEventsV1, u64)> = OnceLock::new();

unsafe extern "system" fn on_tick(user: *mut c_void, raw: *const GameEventV1) {
    // SAFETY: user is the original host table. Borrow the event only for this call.
    let Ok(host) = (unsafe { Host::from_raw(user.cast()) }) else {
        return;
    };
    let Ok(event) = (unsafe { GameEventV1::from_raw(raw) }) else {
        return;
    };
    if event.kind != TICK {
        return;
    }
    match event.sequence {
        1 => {
            host.log(LOG_INFO, "tick sample 1");
        }
        2 => {
            host.log(LOG_INFO, "tick sample 2");
            if let Some(&(events, token)) = SUBSCRIPTION.get() {
                // SAFETY: this token belongs to this plugin and service.
                unsafe { (events.unsubscribe)(host.context(), token) };
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn on_ready(user: *mut c_void, event: u32) {
    if event != READY {
        return;
    }
    // SAFETY: the host and all returned tables live until process exit.
    let Ok(host) = (unsafe { Host::from_raw(user.cast()) }) else {
        return;
    };
    if let Ok(events) = host.game_events()
        && events.capabilities & TICK != 0
    {
        let mut token = 0;
        // SAFETY: the callback and host pointer remain valid through exit.
        let status =
            unsafe { (events.subscribe)(host.context(), TICK, Some(on_tick), user, &mut token) };
        if status == OK {
            let _ = SUBSCRIPTION.set((events, token));
            return;
        }
    }
    host.log(LOG_INFO, "tick sample unavailable");
}

/// # Safety
/// VODKA supplies the process-lifetime host table and context.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vodka_plugin_init_v1(raw: *const HostV1) -> bool {
    let Ok(host) = (unsafe { Host::from_raw(raw) }) else {
        return false;
    };
    if let Ok(lifecycle) = host.lifecycle() {
        let mut token = 0;
        // SAFETY: the host pointer is valid for the entire subscription.
        let status = unsafe {
            (lifecycle.subscribe)(
                host.context(),
                READY,
                Some(on_ready),
                raw.cast_mut().cast(),
                &mut token,
            )
        };
        if status == OK {
            return true;
        }
    }
    host.log(LOG_INFO, "tick sample unavailable");
    true
}
