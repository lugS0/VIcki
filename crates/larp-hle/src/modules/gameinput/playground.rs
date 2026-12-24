//! Optional validation build. No OS input or user-supplied axes.
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Look {
    request: Option<(Instant, u32, u32)>,
    issued: u32,
    delivered: u32,
}

impl Look {
    fn queue(&mut self, direction: u32, now: Instant) -> u32 {
        if !(1..=4).contains(&direction)
            || self
                .request
                .is_some_and(|(at, _, _)| now.duration_since(at) < Duration::from_millis(500))
            || self.issued >= 64
        {
            return 0;
        }
        self.issued += 1;
        self.request = Some((now, direction, self.issued));
        self.issued
    }

    fn axes(&mut self, now: Instant, neutral: bool) -> Option<(f32, f32)> {
        let (at, direction, ticket) = self.request?;
        if now.duration_since(at) >= Duration::from_millis(220) || !neutral {
            if !neutral {
                self.request = Some((at, 0, ticket));
            }
            return None;
        }
        let axes = match direction {
            1 => (-0.82, 0.0),
            2 => (0.82, 0.0),
            3 => (0.0, 0.66),
            4 => (0.0, -0.66),
            _ => return None,
        };
        self.delivered = ticket;
        Some(axes)
    }
}

static LOOK: Mutex<Look> = Mutex::new(Look {
    request: None,
    issued: 0,
    delivered: 0,
});

static READY: AtomicBool = AtomicBool::new(false);
pub(super) fn script_ready() {
    READY.store(true, Ordering::Release);
}

pub(super) fn apply(mut pad: super::PadState, blocked: bool) -> super::PadState {
    if let Ok(mut gesture) = GESTURE.try_lock()
        && let Some(button) = gesture.sample(Instant::now(), !blocked && !pad.pressed())
    {
        pad.buttons |= button;
        return pad;
    }
    if let Ok(mut look) = LOOK.try_lock()
        && let Some(axes) = look.axes(
            Instant::now(),
            !blocked && pad.right_x.abs() < 0.15 && pad.right_y.abs() < 0.15,
        )
    {
        (pad.right_x, pad.right_y) = axes;
    }
    pad
}

/// Zero queries the last ticket sampled after input filtering. A sampled axis
/// alone cannot show whether the title moved its camera.
pub fn pulse(direction: u32) -> u32 {
    if !READY.load(Ordering::Acquire)
        || std::env::var("VICKIMOD_PLAYGROUND_AUTOMATION").as_deref() != Ok("1")
        || std::env::var_os("LARP_INPUT_SCRIPT").is_none()
        || !std::env::var("VICKIMOD_PLAYGROUND_SESSION")
            .is_ok_and(|s| s.len() == 32 && s.bytes().all(|v| v.is_ascii_hexdigit()))
    {
        return u32::MAX;
    }
    let Ok(mut look) = LOOK.lock() else { return 0 };
    if direction == 0 {
        look.delivered
    } else {
        look.queue(direction, Instant::now())
    }
}

// The validation plugin alone chooses between two fixed gameplay gestures.
// Never accept a button mask, duration or a script from a bridge request.
#[derive(Default)]
struct Gesture {
    pending: Option<(Instant, u32)>,
    issued: u32,
    delivered: u32,
}
impl Gesture {
    fn active(&self, now: Instant) -> bool {
        self.pending
            .is_some_and(|(at, _)| now.saturating_duration_since(at) < Duration::from_millis(1000))
    }
    fn submit(&mut self, command: u32, now: Instant) -> u32 {
        if command == 0 {
            return self.delivered;
        }
        if self.active(now) || self.issued >= 24 {
            return 0;
        }
        let button = match command {
            1 => super::Y,
            2 => super::A,
            _ => return 0,
        };
        self.pending = Some((now, button));
        self.issued += 1;
        self.issued
    }
    fn sample(&mut self, now: Instant, neutral: bool) -> Option<u32> {
        let (at, button) = self.pending?;
        if !neutral {
            self.pending = Some((at, 0));
            return None;
        }
        if button == 0 || now.saturating_duration_since(at) >= Duration::from_millis(210) {
            return None;
        }
        self.delivered = self.issued;
        Some(button)
    }
}
static GESTURE: Mutex<Gesture> = Mutex::new(Gesture {
    pending: None,
    issued: 0,
    delivered: 0,
});
pub fn gesture_active() -> bool {
    GESTURE
        .lock()
        .map(|s| s.active(Instant::now()))
        .unwrap_or(true)
}
pub fn gesture(command: u32) -> u32 {
    if pulse(0) == u32::MAX || std::env::var("VICKIMOD_CORE_SAVE_PROFILE").as_deref() != Ok("7d") {
        return u32::MAX;
    }
    GESTURE
        .lock()
        .map(|mut s| s.submit(command, Instant::now()))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gestures_are_fixed_short_and_cancel_on_input() {
        let mut g = Gesture::default();
        let t = Instant::now();
        assert_eq!(g.submit(3, t), 0);
        assert_eq!(g.submit(1, t), 1);
        assert_eq!(g.sample(t, true), Some(super::super::Y));
        assert_eq!(g.submit(2, t), 0);
        assert!(g.sample(t + Duration::from_millis(210), true).is_none());
        let later = t + Duration::from_secs(2);
        assert_eq!(g.submit(2, later), 2);
        assert!(g.sample(later, false).is_none());
        assert!(g.sample(later, true).is_none());
        assert!(g.active(later + Duration::from_millis(700)));
        assert_eq!(g.submit(0, later), 1);
    }
    #[test]
    fn bounded_pulses_yield_to_input_and_expire_without_replay() {
        let mut look = Look::default();
        let now = Instant::now();
        assert_eq!(look.queue(5, now), 0);
        assert_eq!(look.queue(1, now), 1);
        assert_eq!(look.queue(2, now), 0);
        assert_eq!(look.axes(now, true), Some((-0.82, 0.0)));
        assert_eq!(look.delivered, 1);
        assert_eq!(look.axes(now + Duration::from_millis(220), true), None);
        let later = now + Duration::from_secs(1);
        assert_eq!(look.queue(4, later), 2);
        assert_eq!(look.axes(later, false), None);
        assert_eq!(look.axes(later, true), None);
        assert_eq!(look.delivered, 1);
        look.issued = 64;
        assert_eq!(look.queue(3, later + Duration::from_secs(1)), 0);
    }
}
