//! Standalone plugin. The optional `enabled` boolean defaults to true.
use std::ffi::c_void;
use vicki_mod_api::{Host, HostV1, LOG_INFO, OK, READY, SHUTDOWN, UNAVAILABLE};

unsafe extern "system" fn on_event(user: *mut c_void, event: u32) {
    // SAFETY: initialization passed the immutable host table, live through shutdown.
    let Ok(host) = (unsafe { Host::from_raw(user.cast()) }) else {
        return;
    };
    match event {
        READY => host.log(LOG_INFO, "sample ready"),
        SHUTDOWN => host.log(LOG_INFO, "sample shutdown"),
        _ => return,
    };
}

/// # Safety
/// VIcki supplies a valid host and context through the final event.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vicki_plugin_init_v1(raw: *const HostV1) -> bool {
    let Ok(host) = (unsafe { Host::from_raw(raw) }) else {
        return false;
    };
    let Ok(settings) = host.settings() else {
        return false;
    };
    let key = b"enabled";
    let mut json = [0; 5];
    let mut length = 0;
    // SAFETY: these buffers and the length output live through the synchronous call.
    let status = unsafe {
        (settings.get)(
            host.context(),
            key.as_ptr(),
            key.len(),
            json.as_mut_ptr(),
            json.len(),
            &mut length,
        )
    };
    match (status, json.get(..length)) {
        (UNAVAILABLE, _) | (OK, Some(b"true")) => {}
        (OK, Some(b"false")) => {
            host.log(LOG_INFO, "sample disabled");
            return false;
        }
        _ => return false,
    }

    let Ok(lifecycle) = host.lifecycle() else {
        return false;
    };
    let mut token = 0;
    // SAFETY: the callback and host table remain valid through shutdown.
    let status = unsafe {
        (lifecycle.subscribe)(
            host.context(),
            READY | SHUTDOWN,
            Some(on_event),
            raw.cast_mut().cast(),
            &mut token,
        )
    };
    if status != OK {
        return false;
    }
    host.log(LOG_INFO, "sample initialized");
    true
}
