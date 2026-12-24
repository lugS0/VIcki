//! Validation-only static mesh in the title's 3D image. The upscaler gives us
//! a depth SRV, a writable output and its exact camera on one recording thread.
//! The list may be compute-only, so rasterize 16x16 tiles in a compute pass.
//! No dependency on the menu, back buffer or frame-generation enablement.
mod raster;

use crate::{dlssfg::View, host::HostList};
use std::{
    ffi::c_void,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{Win32::Graphics::Direct3D12::ID3D12Resource, core::Interface};

pub const MAX_VERTICES: usize = 1024;
// One atlas and one depth competition for the whole scene, including
// overlapping objects. Keep this limit in sync with prop.hlsl.
pub const MAX_INDICES: usize = 512 * 3;
pub const MAX_SIDE: u32 = 256;
const LIFE: Duration = Duration::from_millis(500);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub serial: u64,
    /// Recorded dispatches, not an assertion that pixels passed depth.
    pub draws: u64,
    pub status: u32,
    pub depth: u32,
}

pub struct Mesh<'a> {
    pub vertices: &'a [Vertex],
    pub indices: &'a [u16],
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
}

struct Geometry {
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
    rgba: Vec<u8>,
    size: [u32; 2],
}

impl Mesh<'_> {
    fn valid(&self) -> bool {
        (1..=MAX_SIDE).contains(&self.width)
            && (1..=MAX_SIDE).contains(&self.height)
            && self.rgba.len() == (4 * self.width * self.height) as usize
            && (3..=MAX_VERTICES).contains(&self.vertices.len())
            && (3..=MAX_INDICES).contains(&self.indices.len())
            && self.indices.len().is_multiple_of(3)
            && self
                .indices
                .iter()
                .all(|&i| usize::from(i) < self.vertices.len())
            && self.vertices.iter().all(|v| {
                v.position.iter().all(|x| x.abs() <= 5.)
                    && v.uv.iter().all(|x| (0.0..=1.0).contains(x))
            })
    }
}

#[derive(Clone)]
struct Instance {
    mesh: Arc<Geometry>,
    position: [f32; 3],
    heading: f32,
    last: Instant,
    stats: Stats,
}

#[derive(Default)]
struct Slot(Option<Instance>);

impl Slot {
    fn submit(
        &mut self,
        serial: u64,
        position: [f32; 3],
        heading: f32,
        mesh: Mesh<'_>,
        now: Instant,
    ) -> bool {
        if serial == 0
            || !position.iter().all(|x| x.abs() < 50000.)
            || !heading.is_finite()
            || !mesh.valid()
        {
            return false;
        }
        if let Some(active) = self.0.as_mut()
            && active.stats.serial == serial
        {
            // Geometry is immutable for a serial. Refresh only its transform.
            active.position = position;
            active.heading = heading;
            active.last = now;
            if active.stats.status == 6 {
                active.stats.status = 1;
            }
            return true;
        }
        self.0 = Some(Instance {
            mesh: Arc::new(Geometry {
                vertices: mesh.vertices.to_vec(),
                indices: mesh.indices.to_vec(),
                rgba: mesh.rgba.to_vec(),
                size: [mesh.width, mesh.height],
            }),
            position,
            heading,
            last: now,
            stats: Stats {
                serial,
                status: 1,
                ..Stats::default()
            },
        });
        true
    }
    fn fresh(&mut self, now: Instant) -> Option<&Instance> {
        let i = self.0.as_mut()?;
        if now.saturating_duration_since(i.last) >= LIFE {
            i.stats.status = 6;
            i.stats.depth = 0;
            None
        } else {
            Some(i)
        }
    }
}

static SLOT: Mutex<Slot> = Mutex::new(Slot(None));
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn submit(serial: u64, position: [f32; 3], heading: f32, mesh: Mesh<'_>) -> bool {
    let Ok(mut slot) = SLOT.lock() else {
        return false;
    };
    if !slot.submit(serial, position, heading, mesh, Instant::now()) {
        return false;
    }
    ACTIVE.store(true, Ordering::Release);
    true
}
pub fn clear() {
    if let Ok(mut slot) = SLOT.lock() {
        slot.0 = None;
        ACTIVE.store(false, Ordering::Release);
    }
}
pub fn stats() -> Stats {
    let Ok(mut slot) = SLOT.lock() else {
        return Stats::default();
    };
    slot.fresh(Instant::now());
    slot.0.as_ref().map_or_else(Stats::default, |i| i.stats)
}
pub(crate) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

pub(crate) struct Frame {
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub planes: [f32; 2],
    pub fov: f32,
    pub inverted: bool,
    pub hdr: bool,
}

// Transform in double precision before converting to render pixels. This avoids
// subtracting large, rounded translations in a distant part of the world.
fn project(view: &View, position: [f64; 3], size: [u32; 2]) -> Option<[f32; 4]> {
    let mul = |p: [f64; 4], m: &[[f64; 4]; 4]| -> [f64; 4] {
        std::array::from_fn(|j| (0..4).map(|k| p[k] * m[k][j]).sum())
    };
    let [x, y, z] = position;
    let [a, b, d, w] = mul(mul([x, y, z, 1.], &view.from_world), &view.to_clip);
    if w <= 0. || d < 0. || d > w {
        return None;
    }
    let out = [
        ((0.5 + a * 0.5 / w) * f64::from(size[0])) as f32,
        ((0.5 - b * 0.5 / w) * f64::from(size[1])) as f32,
        (d / w) as f32,
        (1. / w) as f32,
    ];
    out.iter().all(|v| v.is_finite()).then_some(out)
}

struct Projected {
    origin: [u32; 2],
    groups: [u32; 2],
    vertices: Vec<[f32; 8]>,
    triangles: Vec<[u32; 4]>,
}

impl Instance {
    fn project(&self, view: &View, size: [u32; 2]) -> Option<Projected> {
        let (sin, cos) = f64::from(self.heading).to_radians().sin_cos();
        let [x, y, z] = self.position.map(f64::from);
        let mut lo = size;
        let mut hi = [0, 0];
        let mut vertices = Vec::with_capacity(self.mesh.vertices.len());
        // Conservative near-plane rejection for the entire prop. Never draw a
        // partial mesh or project a vertex behind the camera onto the scene.
        for v in &self.mesh.vertices {
            let [a, b, c] = v.position.map(f64::from);
            let pos = [a * cos - b * sin, a * sin + b * cos, c];
            let p = project(view, [x + pos[0], y + pos[1], z + c], size)?;
            for i in 0..2 {
                lo[i] = lo[i].min(p[i].floor() as u32);
                hi[i] = hi[i].max(p[i].ceil() as u32).min(size[i]);
            }
            vertices.push([
                p[0],
                p[1],
                p[2],
                p[3],
                v.uv[0] * p[3],
                v.uv[1] * p[3],
                0.,
                0.,
            ]);
        }
        if lo[0] >= hi[0] || lo[1] >= hi[1] {
            return None;
        }
        let groups = std::array::from_fn(|i| (hi[i] - lo[i]).div_ceil(16));
        let triangles = self
            .mesh
            .indices
            .chunks_exact(3)
            .map(|t| {
                let v = |i: usize| self.mesh.vertices[t[i] as usize].position;
                let a = v(0);
                let edge = |i| -> [f32; 3] {
                    let b = v(i);
                    std::array::from_fn(|j| b[j] - a[j])
                };
                let [u, v, w] = edge(1);
                let [p, q, r] = edge(2);
                let n = [v * r - w * q, w * p - u * r, u * q - v * p];
                let norm = n[0].hypot(n[1]).hypot(n[2]).max(1e-12);
                // The material is linear here. A sky fill keeps vertical
                // panels legible. Rotate normals into world space so the
                // directional key stays fixed as an instance turns.
                let nx = n[0] * cos as f32 - n[1] * sin as f32;
                let ny = n[0] * sin as f32 + n[1] * cos as f32;
                let sky = (n[2] / norm).max(0.);
                let key = ((0.48 * nx - 0.36 * ny + 0.8 * n[2]) / norm).max(0.);
                let light = 0.85 + 0.24 * sky + 0.52 * key;
                [
                    u32::from(t[0]),
                    u32::from(t[1]),
                    u32::from(t[2]),
                    light.to_bits(),
                ]
            })
            .collect();
        Some(Projected {
            origin: lo,
            groups,
            vertices,
            triangles,
        })
    }
}

pub(crate) fn record(
    list: &HostList,
    state: &mut crate::draw::State,
    depth: *mut c_void,
    output: *mut c_void,
    f: Frame,
) {
    let snapshot = {
        let Ok(mut slot) = SLOT.try_lock() else {
            return;
        };
        let Some(i) = slot.fresh(Instant::now()) else {
            ACTIVE.store(false, Ordering::Release);
            return;
        };
        i.clone()
    };
    let render = || {
        let view = View::current(f.planes, f.fov, f.inverted).ok_or(3u32)?;
        let shape = snapshot.project(&view, f.upscale).ok_or(3u32)?;
        // SAFETY: the caller has just dispatched the upscaler using these
        // same borrowed host resources. The list retains them for execution.
        let (d, out) = unsafe {
            (
                ID3D12Resource::from_raw_borrowed(&depth),
                ID3D12Resource::from_raw_borrowed(&output),
            )
        };
        raster::draw(
            list,
            d.ok_or(4u32)?,
            out.ok_or(4u32)?,
            &f,
            &snapshot.mesh,
            &shape,
        )
    };
    let result = render();
    if result.is_ok() {
        state.after_foreign(list)
    }
    if let Ok(mut guard) = SLOT.lock()
        && let Some(i) = guard.0.as_mut()
        && Arc::ptr_eq(&snapshot.mesh, &i.mesh)
    {
        let status = result.err().unwrap_or(2);
        if status != i.stats.status && i.stats.status == 1 {
            tracing::info!(
                serial = i.stats.serial,
                status,
                inverted = f.inverted,
                "world prop: first upscaler result"
            );
        }
        i.stats.status = status;
        i.stats.depth = if status == 2 {
            1 + u32::from(f.inverted)
        } else {
            0
        };
        i.stats.draws = i.stats.draws.saturating_add(u64::from(status == 2));
    }
}

#[cfg(test)]
mod tests;
