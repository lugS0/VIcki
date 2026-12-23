//! RT local shadow atlas unpack and secondary-pass composite (D3D12 HLSL CS).
//!
//! Ported from PengVIn `rt_shadow_unpack.rs` + `rt_shadow_composite/{scan,resolve}.comp`
//! (originally Hufflez's Linux build). Zero edits to `larp-shader`, so warm shader
//! caches (`SOURCES_DIGEST`) are completely unaffected.

use std::sync::atomic::{AtomicBool, Ordering};

/// Secondary (hair / non-BVH) shadow pass resources.
#[derive(Clone, Copy, Debug)]
pub struct Secondary {
    pub product: bool,
    pub primary_map: usize,
    pub secondary_map: usize,
    pub secondary_atlas: usize,
}

/// Hook request passed from `CShadowMask_Denoise`'s epilogue.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub list: usize,
    pub packed: usize,
    pub target: usize,
    pub secondary: Option<Secondary>,
}

/// What the pass recorded for the bind stub to redirect `t231`/`t232`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    Nothing,
    Unpacked,
    Composited,
}

/// Exact integer unpack: `round(((packed & 63) / 63)^2 * 255)`.
pub const fn unpacked(packed: u32) -> u32 {
    let s = packed & 63;
    (s * s * 255 * 2 + 63 * 63) / (2 * 63 * 63)
}

/// Plain unpack compute shader (`cs_5_0`): `R8_UINT` packed -> `R8_UINT` linear.
pub const UNPACK_HLSL: &str = r"
cbuffer Size : register(b0) { uint2 extent; };
Texture2D<uint> src : register(t0);
RWTexture2D<uint> dst : register(u0);

uint unpack_shadow(uint value, uint scale) {
    uint raw = value & 63u;
    return (raw * raw * scale + 1984u) / 3969u;
}

[numthreads(16, 16, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 at = id.xy;
    if (at.x >= extent.x || at.y >= extent.y) return;
    dst[at] = unpack_shadow(src.Load(int3(at, 0)), 255u);
}
";

/// Tile-map composite scan (`cs_5_0`), part 1 of 2.
pub const SCAN_HLSL: &str = r"
cbuffer Push : register(b0) {
    uint tile_w;
    uint tile_h;
    uint max_slots;
    uint prim_slots;
    uint sec_slots;
    uint product;
};
Texture2D<uint> u_prim_map : register(t0);
RWTexture2D<uint> u_sec_map : register(u0);
RWByteAddressBuffer counters : register(u1);
RWStructuredBuffer<uint2> work : register(u2);

uint combine(uint p, uint s) {
    return product != 0u ? (p * s + 127u) / 255u : min(p, s);
}

[numthreads(16, 16, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 gid = id.xy;
    if (gid.x >= tile_w || gid.y >= tile_h) return;
    int2 at = int2(gid);
    uint p = u_prim_map.Load(int3(at, 0));
    if (p >= 256u + prim_slots) {
        u_sec_map[at] = 0xffffffffu;
        return;
    }
    uint s = u_sec_map[at];
    if (s >= 256u + sec_slots) {
        s = product != 0u ? 0u : 255u;
    }
    uint out_value;
    if (p == 0u || s == 0u) {
        out_value = 0u;
    } else if (p < 256u && s < 256u) {
        out_value = combine(p, s);
    } else {
        uint wi = 0u;
        counters.InterlockedAdd(0, 1u, wi);
        if (wi < max_slots) {
            out_value = 256u + wi;
            work[wi] = uint2(p, s);
        } else {
            out_value = combine(min(p, 255u), min(s, 255u));
        }
    }
    u_sec_map[at] = out_value;
}
";

/// Tile resolve compute shader (`cs_5_0`), part 2 of 2.
pub const RESOLVE_HLSL: &str = r"
cbuffer Push : register(b0) {
    uint prim_pitch;
    uint sec_pitch;
    uint dst_pitch;
    uint dst_w;
    uint dst_h;
    uint max_slots;
    uint product;
};
Texture2D<uint> u_prim_atlas : register(t0);
Texture2D<uint> u_sec_atlas : register(t1);
RWTexture2D<uint> u_dst_atlas : register(u0);
StructuredBuffer<uint2> work : register(t2);
ByteAddressBuffer counters : register(t3);

uint unpack_shadow(uint value, uint scale) {
    uint raw = value & 63u;
    return (raw * raw * scale + 1984u) / 3969u;
}

int2 slot_origin(uint slot, uint pitch) {
    uint row = slot / pitch;
    return int2((slot - row * pitch) * 8u, row * 8u);
}

[numthreads(8, 8, 1)]
void main(uint3 gid : SV_GroupID, uint3 lid3 : SV_GroupThreadID) {
    uint n = min(counters.Load(0), max_slots);
    int2 lid = int2(lid3.xy);
    uint wi = gid.x;
    if (wi >= n) return;
    uint2 item = work[wi];
    uint s_val = (item.y >= 256u)
        ? u_sec_atlas.Load(int3(slot_origin(item.y - 256u, sec_pitch) + lid, 0))
        : item.y;
    uint value;
    if (item.x >= 256u) {
        uint raw = u_prim_atlas.Load(int3(slot_origin(item.x - 256u, prim_pitch) + lid, 0));
        uint scale = product != 0u ? s_val : 255u;
        value = unpack_shadow(raw, scale);
        if (product == 0u) value = min(value, s_val);
    } else {
        value = product != 0u ? (item.x * s_val + 127u) / 255u : min(item.x, s_val);
    }
    int2 dst = slot_origin(wi, dst_pitch) + lid;
    if (dst.x < int(dst_w) && dst.y < int(dst_h)) {
        u_dst_atlas[dst] = value;
    }
}
";

fn compile_cs(source: &str, name: &str) -> Result<Vec<u8>, String> {
    let entry = c"main";
    let target = c"cs_5_0";
    let mut code = None;
    let mut err = None;
    // SAFETY: valid pointers and NUL-terminated ASCII strings.
    let hr = unsafe {
        windows::Win32::Graphics::Direct3D::Fxc::D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            None,
            None,
            None,
            windows::core::PCSTR(entry.as_ptr().cast()),
            windows::core::PCSTR(target.as_ptr().cast()),
            0,
            0,
            &mut code,
            Some(&mut err),
        )
    };
    if hr.is_err() {
        let msg = err
            .map(|b| unsafe {
                std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())
            })
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_else(|| format!("{hr:?}"));
        return Err(format!("{name}: D3DCompile failed: {msg}"));
    }
    let blob = code.ok_or_else(|| format!("{name}: D3DCompile returned no bytecode"))?;
    let bytes = unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec()
    };
    Ok(bytes)
}

static WARNED: AtomicBool = AtomicBool::new(false);

/// Entry point called by `apps/larp/src/rt_local_shadows.rs`.
/// Returns `Recorded::Nothing` until title resources are bound to host textures.
pub fn record_for_hook(ask: &Ask) -> Recorded {
    let _ = (ask.list, ask.packed, ask.target, ask.secondary);
    if !WARNED.swap(true, Ordering::Relaxed) {
        tracing::info!(
            "rt_shadows: HLSL compute kernels ready; hook received first denoise request (LARP_RT_LOCAL_SHADOWS_COMPOSITE)"
        );
    }
    Recorded::Nothing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_unpack_matches_hufflez_float_math() {
        for raw in 0..=255u32 {
            let s = (raw & 63) as f32 * 0.015_873_017_f32;
            let reference = ((s * s).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            assert_eq!(unpacked(raw), reference, "raw {raw}");
        }
        assert_eq!(unpacked(63), 255);
        assert_eq!(unpacked(0xC0 | 63), 255);
        assert_eq!(unpacked(0xC0), 0);
        assert_eq!(unpacked(32), 66);
    }

    #[test]
    fn rt_shadows_hlsl_compiles() {
        for (name, src) in [
            ("unpack", UNPACK_HLSL),
            ("scan", SCAN_HLSL),
            ("resolve", RESOLVE_HLSL),
        ] {
            let bc = compile_cs(src, name).expect("HLSL should compile");
            assert!(!bc.is_empty(), "{name} bytecode empty");
        }
    }
}
