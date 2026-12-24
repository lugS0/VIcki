//! Managed interaction input. Expose only the two station controls.
//! No synthetic input, character stream or general keyboard polling API.
use super::{B, KeyState, LastInput, Y};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Buttons {
    last: Option<Instant>,
    state: u32,
    activate: u16,
    cancel: u16,
}

impl Buttons {
    fn update(
        &mut self,
        now: Instant,
        keys: [Option<u32>; 2],
        held: impl Fn(u8) -> bool,
        buttons: u32,
        focused: bool,
    ) {
        if !focused {
            self.last = None;
            return;
        }
        // A remapped Loot binding takes priority over Backspace.
        let [a, b] = keys.map(|k| k.and_then(|v| u8::try_from(v).ok()).unwrap_or(0));
        let pressed = buttons & Y != 0 || [a, b].iter().any(|&k| k != 0 && held(k));
        let cancelled = buttons & B != 0 || (![a, b].contains(&8) && held(8));
        let state = 1
            | (pressed as u32) << 1
            | (cancelled as u32) << 2
            | u32::from(a) << 8
            | u32::from(b) << 16;
        let continuous = self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(200))
            && self.state >> 8 == state >> 8;
        if continuous && cancelled && self.state & 4 == 0 {
            self.cancel = self.cancel.wrapping_add(1);
        } else if continuous && pressed && !cancelled && self.state & 6 == 0 {
            self.activate = self.activate.wrapping_add(1);
        }
        self.last = Some(now);
        self.state = state;
    }

    fn bits(&self, now: Instant, device: Option<LastInput>) -> u64 {
        if self
            .last
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(200))
        {
            return 0;
        }
        u64::from(self.state)
            | (u64::from(device.map_or(0, LastInput::code)) << 24)
            | (u64::from(self.activate) << 32)
            | (u64::from(self.cancel) << 48)
    }
}

static BUTTONS: LazyLock<Mutex<Buttons>> = LazyLock::new(Default::default);
static ENABLED: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("VICKIMOD_PLAYGROUND_AUTOMATION").as_deref() == Ok("1")
        && std::env::var("VICKIMOD_PLAYGROUND_SESSION")
            .is_ok_and(|s| s.len() == 32 && s.bytes().all(|v| v.is_ascii_hexdigit()))
});

pub(super) fn observe(focused: bool, keys: &[KeyState], buttons: u32) {
    if !*ENABLED {
        return;
    }
    let mapped = crate::keymap::loot_keys();
    let ready = focused && !super::f10_open() && !super::playground::gesture_active();
    if let Ok(mut input) = BUTTONS.try_lock() {
        input.update(
            Instant::now(),
            mapped,
            |k| keys.iter().any(|s| s.virtual_key == k),
            buttons,
            ready,
        );
    }
}

/// Low bits are readiness, held loot and held cancel. Bytes 1-3 hold
/// configured virtual keys and last device. Two rising-edge counters
/// survive a tap between game frames. A stale or blocked poll returns 0.
pub fn read() -> u64 {
    if !*ENABLED || super::f10_open() || super::playground::gesture_active() {
        return 0;
    }
    BUTTONS
        .try_lock()
        .map_or(0, |p| p.bits(Instant::now(), super::last_input()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_edges_respect_remaps_release_and_focus() {
        let now = Instant::now();
        let mut s = Buttons::default();
        let keys = [Some(70), Some(71)];
        for vk in [0, 69, 70, 70, 0, 71, 0] {
            s.update(now, keys, |k| k == vk, 0, true);
        }
        assert_eq!(s.activate, 2);
        s.update(now, keys, |_| false, Y | B, true);
        assert_eq!((s.activate, s.cancel), (2, 1));
        s.update(now, keys, |_| false, 0, false);
        assert_eq!(s.bits(now, None), 0);
        for buttons in [Y, 0, Y] {
            s.update(now, keys, |_| false, buttons, true)
        }
        assert_eq!(s.activate, 3);
        let bits = s.bits(now, Some(LastInput::PlayStationPad));
        assert_eq!(
            bits,
            (1 << 48) | (3 << 32) | (3 << 24) | (71 << 16) | (70 << 8) | 3
        );
        assert_eq!(s.bits(now + Duration::from_secs(1), None), 0);
    }
}
