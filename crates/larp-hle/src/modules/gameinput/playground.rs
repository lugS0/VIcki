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
        || std::env::var("SIX_PLAYGROUND_AUTOMATION").as_deref() != Ok("1")
        || std::env::var_os("LARP_INPUT_SCRIPT").is_none()
        || !std::env::var("SIX_PLAYGROUND_SESSION")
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

#[cfg(test)]
mod tests {
    use super::*;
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
