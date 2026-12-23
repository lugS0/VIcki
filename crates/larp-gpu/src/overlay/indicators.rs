//! Short-lived world cues projected by the title. Reuse the DX12 back-buffer
//! pass and its retirement rules. No guest data is retained by pointer.
use super::copy::{self, Output, Pool, Prepared};
use super::fit::Fit;
use crate::host::Host;
use larp_overlay::{
    Canvas, Picture, Point, Rgb, Size,
    text::{Face, TextStyle, measure},
};
use std::sync::{
    Arc, LazyLock, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

pub const LIMIT: usize = 16;
const COLORS: [[u8; 3]; 6] = [
    [86, 238, 151],
    [255, 172, 63],
    [100, 215, 255],
    [255, 210, 93],
    [105, 164, 255],
    [70, 222, 197],
];
const LIFE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct Anchor {
    pub x: f32,
    pub y: f32,
    pub style: u32,
    pub alpha: u32,
}

#[derive(Default)]
struct Frame {
    anchors: [Anchor; LIMIT],
    count: usize,
    label: String,
    at: Option<Instant>,
}

impl Frame {
    fn set(&mut self, anchors: &[Anchor], label: &str, now: Instant) -> bool {
        if anchors.len() > LIMIT
            || label.len() > 96
            || label.chars().any(char::is_control)
            || (anchors.is_empty() && !label.is_empty())
            || anchors.iter().any(|a| {
                !(0.0..=1.0).contains(&a.x)
                    || !(0.0..=1.0).contains(&a.y)
                    || a.style >= COLORS.len() as u32
                    || !(1..=255).contains(&a.alpha)
            })
        {
            return false;
        }
        self.anchors[..anchors.len()].copy_from_slice(anchors);
        self.count = anchors.len();
        self.label.clear();
        self.label.push_str(label);
        self.at = Some(now);
        true
    }
    fn fresh(&self, now: Instant) -> bool {
        self.count != 0
            && self
                .at
                .is_some_and(|t| now.saturating_duration_since(t) < LIFE)
    }
}

static FRAME: Mutex<Option<Frame>> = Mutex::new(None);
static SHOWN: AtomicBool = AtomicBool::new(false);

pub fn submit(anchors: &[Anchor], label: &str) -> bool {
    let Ok(mut guard) = FRAME.lock() else {
        return false;
    };
    if !guard
        .get_or_insert_default()
        .set(anchors, label, Instant::now())
    {
        return false;
    }
    SHOWN.store(!anchors.is_empty(), Ordering::Release);
    true
}

pub(super) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

// A small outlined chevron. Coverage and premultiplication are done once
// per size and colour. The point, not the texture centre, follows the anchor.
fn glyph(side: u32, style: usize, alpha: u32) -> Picture {
    let mut pixels = Vec::with_capacity((side * side) as usize);
    let mut opacity = Vec::with_capacity(pixels.capacity());
    let scale = side as f32 / 32.;
    for row in 0..side {
        for col in 0..side {
            let x = ((col as f32 + 0.5) / scale - 16.).abs();
            let y = (row as f32 + 0.5) / scale - 26.;
            let t = ((x * 10. - y * 8.) / 164.).clamp(0., 1.);
            let d = (x - t * 10.).hypot(y + t * 8.);
            let cover = ((4.4 - d) * scale + 0.5).clamp(0., 1.);
            let ink = ((2.6 - d) * scale + 0.5).clamp(0., 1.);
            let a = (alpha as f32 * cover).round() as u8;
            pixels.push(
                COLORS[style]
                    .map(|c| ((16. + (c as f32 - 16.) * ink) * f32::from(a) / 255.).round() as u8),
            );
            opacity.push(a);
        }
    }
    Picture {
        width: side,
        height: side,
        pixels,
        alpha: opacity,
        corner: 0,
    }
}

fn caption(label: &str, scale: f32) -> Picture {
    let style = TextStyle::new(Face::Bold, 15.);
    let width = measure(label, style).ceil() + 28.;
    let mut canvas = Canvas::panel(Size::new(width, 32.), scale, Rgb([14, 20, 26]), 90);
    canvas.text(Point::new(14., 21.), label, style, Rgb([250, 251, 255]));
    canvas.finish(9.)
}

#[derive(Default)]
struct Tile {
    pool: Arc<Mutex<Pool>>,
    panel: Option<Arc<Prepared>>,
    size: (u32, u32),
    alpha: u32,
    label: String,
}
static CACHE: LazyLock<Mutex<[Tile; 7]>> =
    LazyLock::new(|| Mutex::new(std::array::from_fn(|_| Tile::default())));

pub(super) fn visit(host: &Host, output: Output, mut draw: impl FnMut(Arc<Prepared>, Fit)) {
    if !shown() {
        return;
    }
    let Ok(guard) = FRAME.try_lock() else { return };
    let Some(frame) = guard.as_ref() else { return };
    if !frame.fresh(Instant::now()) {
        SHOWN.store(false, Ordering::Release);
        return;
    }
    let anchors = frame.anchors;
    let count = frame.count;
    let label = frame.label.clone();
    drop(guard);
    let Ok(mut cache) = CACHE.try_lock() else {
        return;
    };
    let (w, h) = output.size;
    let scale = (h as f32 / 800.).clamp(0.85, 3.);
    let side = (32. * scale).round() as u32;
    let zero = Fit {
        x: 0,
        y: 0,
        scale,
        most: 0.,
    };
    for (i, a) in anchors[..count].iter().enumerate() {
        let style = a.style as usize;
        let x = (a.x * w as f32).round() as u32;
        let y = (a.y * h as f32).round() as u32;
        if x < side / 2 || x + side.div_ceil(2) > w || y < side || y > h {
            continue;
        }
        let tile = &mut cache[style];
        if tile.size != output.size || tile.alpha != a.alpha || tile.panel.is_none() {
            tile.size = output.size;
            tile.alpha = a.alpha;
            tile.panel =
                copy::prepare(host, &tile.pool, output, &glyph(side, style, a.alpha), zero);
        }
        if let Some(panel) = &tile.panel {
            draw(
                panel.clone(),
                Fit {
                    x: x - side / 2,
                    y: y - side,
                    ..zero
                },
            );
        }
        if i == 0 && !label.is_empty() {
            let tile = &mut cache[6];
            if tile.size != output.size || tile.label != label || tile.panel.is_none() {
                tile.size = output.size;
                tile.label.clone_from(&label);
                tile.panel = copy::prepare(host, &tile.pool, output, &caption(&label, scale), zero);
            }
            if let Some(panel) = &tile.panel {
                let (pw, ph) = panel.dimensions();
                if y >= side + ph && pw <= w {
                    draw(
                        panel.clone(),
                        Fit {
                            x: x.saturating_sub(pw / 2).min(w - pw),
                            y: y - side - ph,
                            ..zero
                        },
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_or_stale_frames_cannot_extend_lifetime() {
        let mut f = Frame::default();
        let now = Instant::now();
        let a = Anchor {
            x: 0.5,
            y: 0.5,
            style: 2,
            alpha: 230,
        };
        assert!(f.set(&[a], "Inspect", now));
        assert!(f.fresh(now));
        assert!(!f.set(&[Anchor { x: f32::NAN, ..a }], "", now + LIFE));
        assert!(!f.set(&[a; LIMIT + 1], "", now + LIFE));
        assert!(!f.set(&[a], "a\nb", now + LIFE));
        assert!(!f.fresh(now + LIFE));
        assert!(f.set(&[], "", now));
        assert!(!f.fresh(now));
    }
    #[test]
    fn chevron_is_transparent_and_premultiplied() {
        let img = glyph(32, 2, 230);
        assert_eq!(img.alpha[0], 0);
        assert_eq!(img.alpha[26 * 32 + 16], 230);
        assert!(
            img.pixels
                .iter()
                .zip(img.alpha)
                .all(|(p, a)| p.iter().all(|c| *c <= a))
        );
        assert!(caption("Inspect", 1.).width > 30);
    }
}
