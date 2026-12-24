//! One opt-in static prop for managed Playground. The caller owns input spans
//! until submit returns. Only owned, validated data reaches the renderer.
use super::*;
use larp_gpu::world_props::{self as gpu, Mesh, Stats, Vertex};

#[repr(C)]
pub(super) struct Table {
    pub(super) size: u32,
    version: u32,
    submit: unsafe extern "system" fn(*mut c_void, *const Prop) -> i32,
    read: unsafe extern "system" fn(*mut c_void, *mut Stats) -> i32,
}
#[repr(C)]
struct Prop {
    serial: u64,
    position: [f32; 3],
    heading: f32,
    vertices: *const Vertex,
    vertex_count: usize,
    indices: *const u16,
    index_count: usize,
    rgba: *const u8,
    width: u32,
    height: u32,
}

pub(super) static TABLE: Table = Table {
    size: size_of::<Table>() as u32,
    version: ABI_VERSION,
    submit,
    read,
};

pub(super) fn enabled(plugin: &Context) -> bool {
    plugin.id == "plugin-vickimod_playground.asi"
        && std::env::var("VICKI_WORLD_PROPS").as_deref() == Ok("1")
        && std::env::var("VICKIMOD_CORE_SAVE_PROFILE").as_deref() == Ok("7d")
}

unsafe extern "system" fn submit(raw: *mut c_void, prop: *const Prop) -> i32 {
    status(|| {
        // SAFETY: the trusted caller passes the original service context.
        if !enabled(unsafe { context(raw)? }) {
            return Err(UNAVAILABLE);
        }
        if prop.is_null() {
            gpu::clear();
            return Ok(());
        }
        if !prop.is_aligned() {
            return Err(INVALID);
        }
        // SAFETY: the provider supplies a complete descriptor until return.
        let p = unsafe { &*prop };
        if p.vertex_count > gpu::MAX_VERTICES
            || p.index_count > gpu::MAX_INDICES
            || p.width > gpu::MAX_SIDE
            || p.height > gpu::MAX_SIDE
        {
            return Err(LIMIT);
        }
        if p.vertices.is_null()
            || !p.vertices.is_aligned()
            || p.indices.is_null()
            || !p.indices.is_aligned()
            || p.rgba.is_null()
        {
            return Err(INVALID);
        }
        // SAFETY: the provider guarantees readable input spans for this call.
        // Counts are bounded before slicing. Submission copies synchronously.
        let mesh = unsafe {
            Mesh {
                vertices: std::slice::from_raw_parts(p.vertices, p.vertex_count),
                indices: std::slice::from_raw_parts(p.indices, p.index_count),
                rgba: std::slice::from_raw_parts(p.rgba, (4 * p.width * p.height) as usize),
                width: p.width,
                height: p.height,
            }
        };
        gpu::submit(p.serial, p.position, p.heading, mesh)
            .then_some(())
            .ok_or(INVALID)
    })
}

unsafe extern "system" fn read(raw: *mut c_void, out: *mut Stats) -> i32 {
    status(|| {
        // SAFETY: the trusted caller passes the original service context.
        if !enabled(unsafe { context(raw)? }) {
            return Err(UNAVAILABLE);
        }
        if out.is_null() || !out.is_aligned() {
            return Err(INVALID);
        }
        // SAFETY: the caller supplies a writable, aligned Stats instance.
        unsafe { out.write(gpu::stats()) };
        Ok(())
    })
}

#[test]
fn validation_prop_layout_and_owner() {
    assert_eq!(size_of::<Prop>(), 72);
    assert_eq!(size_of::<Stats>(), 24);
    assert_eq!(size_of::<Vertex>(), 20);
    assert_eq!(size_of::<Table>(), 24);
    let other = Context::new(Path::new("mods/other.asi"), None);
    assert!(!enabled(&other));
}
