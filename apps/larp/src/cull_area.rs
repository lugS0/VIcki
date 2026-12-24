//! Far-plane corners of the cull view computed in double precision so nearby
//! flowers/props at the edge of the area do not flicker on single frames.
//! Ported from PengVIn. Default ON; set `LARP_CULL_AREA_F64=0` or `off` to disable.

use std::sync::OnceLock;

const CORNER_FN_AT: usize = 0x55c_a220;
const CORNER_FN_BYTES: &[u8] = &[
    0x48, 0x81, 0xec, 0x88, 0x00, 0x00, 0x00, 0xc5, 0x78, 0x29, 0x6c, 0x24, 0x70, 0xc5, 0x78, 0x29, 0x64, 0x24,
    0x60, 0xc5, 0x78, 0x29, 0x5c, 0x24, 0x50, 0xc5, 0x78, 0x29, 0x54, 0x24, 0x40, 0xc5, 0x78, 0x29, 0x4c, 0x24,
    0x30, 0xc5, 0x78, 0x29, 0x44, 0x24, 0x20, 0xc5, 0xf8, 0x29, 0x7c, 0x24, 0x10, 0xc5, 0xf8, 0x29, 0x34, 0x24,
    0xc5, 0xf8, 0x28, 0xa9, 0x90, 0x00, 0x00, 0x00, 0xc4, 0xe2, 0x79, 0x18, 0x41, 0x44, 0xc5, 0x78, 0x28, 0x81,
    0xb0, 0x00, 0x00, 0x00, 0xc4, 0x62, 0x79, 0x18, 0x49, 0x4c, 0xc5, 0xf8, 0x28, 0xb1, 0x80, 0x00, 0x00, 0x00,
    0xc4, 0xe2, 0x79, 0x18, 0x59, 0x40, 0xc5, 0xf8, 0x28, 0xb9, 0xa0, 0x00, 0x00, 0x00,
];

const CALLS: [(usize, [u8; 5]); 8] = [
    (0xa1_c6c9, [0xe8, 0x52, 0xdb, 0xba, 0x04]),
    (0xa1_c6e6, [0xe8, 0x35, 0xdb, 0xba, 0x04]),
    (0xa1_c703, [0xe8, 0x18, 0xdb, 0xba, 0x04]),
    (0xa1_c720, [0xe8, 0xfb, 0xda, 0xba, 0x04]),
    (0xa1_c8ab, [0xe8, 0x70, 0xd9, 0xba, 0x04]),
    (0xa1_c8cd, [0xe8, 0x4e, 0xd9, 0xba, 0x04]),
    (0xa1_c8ef, [0xe8, 0x2c, 0xd9, 0xba, 0x04]),
    (0xa1_c914, [0xe8, 0x07, 0xd9, 0xba, 0x04]),
];

const CAMERA: usize = 0x40;
const PROJECTION: usize = 0x80;
const VIEWPORT: usize = 0x200;

type Corner = unsafe extern "system" fn(*const u8, f32, f32, *mut [f32; 4], *mut [f32; 4]);
static BASE: OnceLock<usize> = OnceLock::new();

type Matrix = [[f64; 4]; 4];

fn widened(m: &[f32; 16]) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| f64::from(m[r * 4 + c])))
}

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}

fn inverse(m: &Matrix) -> Option<Matrix> {
    let mut a = *m;
    let mut inv: Matrix = std::array::from_fn(|r| std::array::from_fn(|c| if r == c { 1.0 } else { 0.0 }));
    for col in 0..4 {
        let pivot = (col..4).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        a.swap(pivot, col);
        inv.swap(pivot, col);
        let d = a[col][col];
        if d == 0.0 || !d.is_finite() {
            return None;
        }
        for c in 0..4 {
            a[col][c] /= d;
            inv[col][c] /= d;
        }
        for r in (0..4).filter(|&r| r != col) {
            let k = a[r][col];
            for c in 0..4 {
                a[r][c] -= k * a[col][c];
                inv[r][c] -= k * inv[col][c];
            }
        }
    }
    Some(inv)
}

fn far_point(camera: &[f32; 16], projection: &[f32; 16], viewport: &[f32; 16], x: f32, y: f32) -> Option<[f32; 4]> {
    let to_viewport = product(&product(&widened(camera), &widened(projection)), &widened(viewport));
    let from_viewport = inverse(&to_viewport)?;
    let at = [f64::from(x), f64::from(y), 1.0, 1.0];
    let h: [f64; 4] = std::array::from_fn(|c| (0..4).map(|k| at[k] * from_viewport[k][c]).sum());
    if h[3] == 0.0 || !h.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some([(h[0] / h[3]) as f32, (h[1] / h[3]) as f32, (h[2] / h[3]) as f32, 1.0])
}

unsafe extern "system" fn corner(slot: *const u8, x: f32, y: f32, near: *mut [f32; 4], far: *mut [f32; 4]) {
    let Some(&base) = BASE.get() else {
        return;
    };
    let title = unsafe { std::mem::transmute::<usize, Corner>(base + CORNER_FN_AT) };
    unsafe { title(slot, x, y, near, far) };
    let matrix = |at: usize| unsafe { std::ptr::read_unaligned(slot.add(at).cast::<[f32; 16]>()) };
    if let Some(point) = far_point(&matrix(CAMERA), &matrix(PROJECTION), &matrix(VIEWPORT), x, y) {
        unsafe { std::ptr::write_unaligned(far, point) };
    }
}

fn enabled() -> bool {
    !std::env::var("LARP_CULL_AREA_F64").is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

pub unsafe fn install(base: usize, size: usize) {
    if !enabled() {
        tracing::info!("title patch: cull_area f64 disabled (LARP_CULL_AREA_F64=0)");
        return;
    }
    let fn_ok = CORNER_FN_AT.checked_add(CORNER_FN_BYTES.len()).is_some_and(|end| end <= size)
        && unsafe { std::slice::from_raw_parts((base + CORNER_FN_AT) as *const u8, CORNER_FN_BYTES.len()) }
            == CORNER_FN_BYTES;
    let calls_differ = CALLS.iter().any(|&(at, call)| {
        at + call.len() > size
            || unsafe { std::slice::from_raw_parts((base + at) as *const u8, call.len()) } != call
    });
    if !fn_ok || calls_differ {
        tracing::debug!("cull area: far corners left to the title (bytes did not match)");
        return;
    }
    BASE.get_or_init(|| base);
    for (at, call) in CALLS {
        if let Err(error) = unsafe { larp_loader::call_site(base + at, &call, corner as *const () as usize) } {
            tracing::warn!(%error, at = %format_args!("+{at:#x}"), "cull area: a far corner left to the title");
            return;
        }
    }
    tracing::info!("cull area: far corners in double precision (LARP_CULL_AREA_F64)");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title_like(c: [f32; 3]) -> ([f32; 16], [f32; 16], [f32; 16]) {
        let camera = [
            0.0, 1.0, 0.0, 0.0,
            -1.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            c[1], -c[0], -c[2], 1.0,
        ];
        let projection = [
            1.218_750_1, 0.0, 0.0, 0.0,
            0.0, 2.166_667, 0.0, 0.0,
            0.0, 0.0, -1.000_005, -1.0,
            0.0, 0.0, -0.050_000_25, 0.0,
        ];
        let viewport = [
            208.0, 0.0, 0.0, 0.0,
            0.0, -120.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            208.0, 120.0, 0.0, 1.0,
        ];
        (camera, projection, viewport)
    }

    #[test]
    fn far_corners_lie_on_the_far_plane_through_the_viewport_corners() {
        let c = [-3805.496_f32, -6096.4756, 2592.5566];
        let (camera, projection, viewport) = title_like(c);
        let p = |i: usize| f64::from(projection[i]);
        let z = p(14) / (p(11) - p(10));
        for (name, x, y, ndc_x, ndc_y) in [
            ("top left", 0.0, 0.0, -1.0, 1.0),
            ("top right", 416.0, 0.0, 1.0, 1.0),
            ("bottom right", 416.0, 240.0, 1.0, -1.0),
            ("bottom left", 0.0, 240.0, -1.0, -1.0),
        ] {
            let seen = [ndc_x * -z / p(0), ndc_y * -z / p(5), z];
            let want = [f64::from(c[0]) + seen[1], f64::from(c[1]) - seen[0], f64::from(c[2]) + seen[2]];
            let got = far_point(&camera, &projection, &viewport, x, y).expect("an invertible view");
            for k in 0..3 {
                assert!((f64::from(got[k]) - want[k]).abs() < 0.01, "{name}[{k}]: {got:?} vs {want:?}");
            }
        }
    }
}
