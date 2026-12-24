//! RT local shadow atlas unpack and secondary-pass composite (D3D12 HLSL CS).
//!
//! Ported from PengVIn `rt_shadow_unpack.rs` + `rt_shadow_composite/{scan,resolve}.comp`
//! (originally Hufflez's Linux build). Zero edits to `larp-shader`, so warm shader
//! caches (`SOURCES_DIGEST`) are completely unaffected.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::barriers::{self, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, LAYOUT_COMMON, WHOLE};
use crate::object::This;
use crate::resource::HostTexture;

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

const UNPACK_GROUP: u32 = 16;
const SCAN_GROUP: u32 = 16;
const TILE: u32 = 8;
const WORK_ITEMS: u64 = 1 << 20;
const RESOLVE_GROUPS: u32 = 4096;
const RING_BLOCKS: u32 = 64;
const BLOCK_SLOTS: u32 = 8;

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
    for (uint wi = gid.x; wi < n; wi += 4096u) {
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

struct Pipeline {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

struct Pass {
    unpack: Pipeline,
    scan: Pipeline,
    resolve: Pipeline,
    heap: ID3D12DescriptorHeap,
    cpu_start: usize,
    gpu_start: u64,
    step: u32,
    next_block: AtomicU32,
    counters: ID3D12Resource,
    work: ID3D12Resource,
    zero_counters: ID3D12Resource,
}

// SAFETY: D3D12 objects are free-threaded; descriptor blocks are allocated atomically.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

impl Pass {
    fn alloc_block(&self) -> (D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE) {
        let block = self.next_block.fetch_add(1, Ordering::Relaxed) % RING_BLOCKS;
        let offset = u64::from(block * BLOCK_SLOTS * self.step);
        (
            D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu_start + offset as usize },
            D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.gpu_start + offset },
        )
    }

    fn slot(&self, base: D3D12_CPU_DESCRIPTOR_HANDLE, index: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: base.ptr + (index * self.step) as usize }
    }
}

fn make_compute_pipeline(
    device: &ID3D12Device,
    name: &str,
    hlsl: &str,
    constants: u32,
    srvs: u32,
    uavs: u32,
) -> Result<Pipeline, String> {
    let ranges = [
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: srvs,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        },
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
            NumDescriptors: uavs,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: srvs,
        },
    ];
    let params = [
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Constants: D3D12_ROOT_CONSTANTS {
                    ShaderRegister: 0,
                    RegisterSpace: 0,
                    Num32BitValues: constants,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: ranges.len() as u32,
                    pDescriptorRanges: ranges.as_ptr(),
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 0,
        pStaticSamplers: std::ptr::null(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    let mut sig_blob = None;
    let mut err_blob = None;
    let hr = unsafe {
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut sig_blob, Some(&mut err_blob))
    };
    if hr.is_err() {
        return Err(format!("{name}: D3D12SerializeRootSignature failed: {hr:?}"));
    }
    let sig_blob = sig_blob.ok_or_else(|| format!("{name}: missing root signature blob"))?;
    let sig_bytes = unsafe {
        std::slice::from_raw_parts(sig_blob.GetBufferPointer().cast::<u8>(), sig_blob.GetBufferSize())
    };
    let root: ID3D12RootSignature = unsafe { device.CreateRootSignature(0, sig_bytes) }
        .map_err(|e| format!("{name}: CreateRootSignature failed: {e}"))?;

    let bytecode = compile_cs(hlsl, name)?;
    let pso_desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
        CS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: bytecode.as_ptr().cast(),
            BytecodeLength: bytecode.len(),
        },
        ..Default::default()
    };
    let pso: ID3D12PipelineState = unsafe { device.CreateComputePipelineState(&pso_desc) }
        .map_err(|e| format!("{name}: CreateComputePipelineState failed: {e}"))?;
    Ok(Pipeline { root, pso })
}

fn create_buffer(
    device: &ID3D12Device,
    size: u64,
    heap_type: D3D12_HEAP_TYPE,
    flags: D3D12_RESOURCE_FLAGS,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource, String> {
    let heap = D3D12_HEAP_PROPERTIES { Type: heap_type, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_UNKNOWN,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let mut out: Option<ID3D12Resource> = None;
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out) }
        .map_err(|e| format!("CreateCommittedResource ({size} B): {e}"))?;
    out.ok_or_else(|| "CreateCommittedResource returned None".to_owned())
}

fn pass() -> Result<&'static Pass, String> {
    static PASS: OnceLock<Result<Pass, String>> = OnceLock::new();
    PASS.get_or_init(|| {
        let host = crate::host::host().ok_or("no host device")?;
        let device = &host.device;
        let unpack = make_compute_pipeline(device, "rt_shadow_unpack", UNPACK_HLSL, 2, 1, 1)?;
        let scan = make_compute_pipeline(device, "rt_shadow_scan", SCAN_HLSL, 6, 1, 3)?;
        let resolve = make_compute_pipeline(device, "rt_shadow_resolve", RESOLVE_HLSL, 7, 4, 1)?;

        let heap_desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: RING_BLOCKS * BLOCK_SLOTS,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        let heap: ID3D12DescriptorHeap = unsafe { device.CreateDescriptorHeap(&heap_desc) }
            .map_err(|e| format!("CreateDescriptorHeap: {e}"))?;
        let cpu_start = unsafe { heap.GetCPUDescriptorHandleForHeapStart().ptr };
        let gpu_start = unsafe { heap.GetGPUDescriptorHandleForHeapStart().ptr };
        let step = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };

        let counters = create_buffer(
            device,
            16,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        )?;
        let work = create_buffer(
            device,
            WORK_ITEMS * 8,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        )?;
        let zero_counters = create_buffer(
            device,
            16,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        unsafe {
            let mut ptr = std::ptr::null_mut();
            zero_counters
                .Map(0, None, Some(&mut ptr))
                .map_err(|e| format!("zero_counters Map: {e}"))?;
            std::ptr::write_bytes(ptr.cast::<u8>(), 0, 16);
            zero_counters.Unmap(0, None);
        }
        Ok(Pass {
            unpack,
            scan,
            resolve,
            heap,
            cpu_start,
            gpu_start,
            step,
            next_block: AtomicU32::new(0),
            counters,
            work,
            zero_counters,
        })
    })
    .as_ref()
    .map_err(Clone::clone)
}

fn is_r8_uint_like(fmt: DXGI_FORMAT) -> bool {
    matches!(fmt, DXGI_FORMAT_R8_UINT | DXGI_FORMAT_R8_TYPELESS)
}

fn is_r32_uint_like(fmt: DXGI_FORMAT) -> bool {
    matches!(fmt, DXGI_FORMAT_R32_UINT | DXGI_FORMAT_R32_TYPELESS)
}

fn get_texture(ptr: usize, check_fmt: fn(DXGI_FORMAT) -> bool, need_uav: bool, what: &str) -> Result<(Arc<HostTexture>, D3D12_RESOURCE_DESC), String> {
    let this = ptr as This;
    if !crate::resource::is_resource(this) {
        return Err(format!("{what}: not one of the title's resources"));
    }
    let tex = crate::resource::host_copy(this).ok_or_else(|| format!("{what}: no host texture"))?;
    let desc = unsafe { tex.texture.GetDesc() };
    if !check_fmt(desc.Format) {
        return Err(format!("{what}: unexpected format {}", desc.Format.0));
    }
    if need_uav && !desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS) {
        return Err(format!("{what}: missing ALLOW_UNORDERED_ACCESS"));
    }
    Ok((tex, desc))
}

fn write_tex_srv(device: &ID3D12Device, tex: &ID3D12Resource, fmt: DXGI_FORMAT, slot: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: fmt,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    unsafe { device.CreateShaderResourceView(tex, Some(&desc), slot) };
}

fn write_tex_uav(device: &ID3D12Device, tex: &ID3D12Resource, fmt: DXGI_FORMAT, slot: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: fmt,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 },
        },
    };
    unsafe { device.CreateUnorderedAccessView(tex, None, Some(&desc), slot) };
}

fn write_raw_buf_uav(device: &ID3D12Device, buf: &ID3D12Resource, bytes: u32, slot: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_UAV {
                FirstElement: 0,
                NumElements: bytes / 4,
                StructureByteStride: 0,
                CounterOffsetInBytes: 0,
                Flags: D3D12_BUFFER_UAV_FLAG_RAW,
            },
        },
    };
    unsafe { device.CreateUnorderedAccessView(buf, None, Some(&desc), slot) };
}

fn write_raw_buf_srv(device: &ID3D12Device, buf: &ID3D12Resource, bytes: u32, slot: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_SRV {
                FirstElement: 0,
                NumElements: bytes / 4,
                StructureByteStride: 0,
                Flags: D3D12_BUFFER_SRV_FLAG_RAW,
            },
        },
    };
    unsafe { device.CreateShaderResourceView(buf, Some(&desc), slot) };
}

fn write_struct_buf_uav(device: &ID3D12Device, buf: &ID3D12Resource, count: u32, stride: u32, slot: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_UAV {
                FirstElement: 0,
                NumElements: count,
                StructureByteStride: stride,
                CounterOffsetInBytes: 0,
                Flags: D3D12_BUFFER_UAV_FLAG_NONE,
            },
        },
    };
    unsafe { device.CreateUnorderedAccessView(buf, None, Some(&desc), slot) };
}

fn write_struct_buf_srv(device: &ID3D12Device, buf: &ID3D12Resource, count: u32, stride: u32, slot: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_SRV {
                FirstElement: 0,
                NumElements: count,
                StructureByteStride: stride,
                Flags: D3D12_BUFFER_SRV_FLAG_NONE,
            },
        },
    };
    unsafe { device.CreateShaderResourceView(buf, Some(&desc), slot) };
}

fn uav_barrier(resource: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                pResource: unsafe { std::mem::transmute_copy(resource) },
            }),
        },
    }
}

/// Records the plain unpack of `packed` into `target`.
pub fn record_unpack(list: usize, packed: usize, target: usize) -> Result<(), String> {
    let (src, src_desc) = get_texture(packed, is_r8_uint_like, false, "the packed atlas")?;
    let (dst, dst_desc) = get_texture(target, is_r8_uint_like, true, "the unpacked target")?;
    if Arc::ptr_eq(&src, &dst) {
        return Err("the packed atlas and the target are one image".into());
    }
    let (w, h) = (src_desc.Width as u32, src_desc.Height);
    if (dst_desc.Width as u32) < w || dst_desc.Height < h {
        return Err(format!("the target ({}x{}) is smaller than the atlas ({w}x{h})", dst_desc.Width, dst_desc.Height));
    }
    let host = crate::host::host().ok_or("no host device")?;
    let p = pass()?;
    let recorded = crate::list::with_recording(list as This, |host_list, draw_state| {
        let src_layout = host_list.layout_of_now(&src, 0).unwrap_or(LAYOUT_COMMON);
        let dst_layout = host_list.layout_of_now(&dst, 0).unwrap_or(LAYOUT_COMMON);
        let [src_to, src_back] = barriers::around(&src.texture, WHOLE, src_layout, ACCESS_SHADER_RESOURCE);
        let [dst_to, dst_back] = barriers::around(&dst.texture, WHOLE, dst_layout, ACCESS_UNORDERED_ACCESS);
        barriers::record_textures(&host_list.list, &[src_to, dst_to]);

        let (cpu, gpu) = p.alloc_block();
        write_tex_srv(&host.device, &src.texture, DXGI_FORMAT_R8_UINT, p.slot(cpu, 0));
        write_tex_uav(&host.device, &dst.texture, DXGI_FORMAT_R8_UINT, p.slot(cpu, 1));
        let extent = [w, h];
        unsafe {
            host_list.list.SetDescriptorHeaps(&[Some(p.heap.clone())]);
            host_list.list.SetComputeRootSignature(&p.unpack.root);
            host_list.list.SetPipelineState(&p.unpack.pso);
            host_list.list.SetComputeRoot32BitConstants(0, 2, extent.as_ptr().cast(), 0);
            host_list.list.SetComputeRootDescriptorTable(1, gpu);
            host_list.list.Dispatch(w.div_ceil(UNPACK_GROUP), h.div_ceil(UNPACK_GROUP), 1);
        }

        barriers::record_textures(&host_list.list, &[src_back, dst_back]);
        host_list.hold(Box::new((src, dst)));
        draw_state.after_foreign(host_list);
    });
    recorded.ok_or_else(|| "the title's list is not recording".into())
}

/// Records the two-pass composite (`scan` + `resolve`).
pub fn record_composite(list: usize, packed: usize, target: usize, sec: &Secondary) -> Result<(), String> {
    let (prim_at, prim_desc) = get_texture(packed, is_r8_uint_like, false, "the packed atlas")?;
    let (dst, dst_desc) = get_texture(target, is_r8_uint_like, true, "the unpacked target")?;
    let (prim_map, pm_desc) = get_texture(sec.primary_map, is_r32_uint_like, false, "the primary tile map")?;
    let (sec_map, sm_desc) = get_texture(sec.secondary_map, is_r32_uint_like, true, "the secondary tile map")?;
    let (sec_at, sa_desc) = get_texture(sec.secondary_atlas, is_r8_uint_like, false, "the secondary atlas")?;

    let all = [&prim_at, &dst, &prim_map, &sec_map, &sec_at];
    for (i, a) in all.iter().enumerate() {
        if all[i + 1..].iter().any(|b| Arc::ptr_eq(a, b)) {
            return Err("two of the composite's images are one".into());
        }
    }
    let (pw, ph) = (prim_desc.Width as u32, prim_desc.Height);
    let (dw, dh) = (dst_desc.Width as u32, dst_desc.Height);
    let (tw, th) = (pm_desc.Width as u32, pm_desc.Height);
    let (sw, sh) = (sm_desc.Width as u32, sm_desc.Height);
    let (aw, ah) = (sa_desc.Width as u32, sa_desc.Height);
    if dw < pw || dh < ph || sw != tw || sh != th || pw < TILE || ph < TILE || aw < TILE || ah < TILE {
        return Err(format!("sizes: atlas {pw}x{ph}, target {dw}x{dh}, tile maps {tw}x{th}/{sw}x{sh}, sec atlas {aw}x{ah}"));
    }
    let (prim_pitch, sec_pitch, dst_pitch) = (pw / TILE, aw / TILE, dw / TILE);
    let max_slots = dst_pitch * (dh / TILE);
    if u64::from(max_slots) > WORK_ITEMS {
        return Err(format!("{max_slots} atlas slots, work list holds {WORK_ITEMS}"));
    }

    let host = crate::host::host().ok_or("no host device")?;
    let p = pass()?;
    let recorded = crate::list::with_recording(list as This, |host_list, draw_state| {
        let l_pa = host_list.layout_of_now(&prim_at, 0).unwrap_or(LAYOUT_COMMON);
        let l_ds = host_list.layout_of_now(&dst, 0).unwrap_or(LAYOUT_COMMON);
        let l_pm = host_list.layout_of_now(&prim_map, 0).unwrap_or(LAYOUT_COMMON);
        let l_sm = host_list.layout_of_now(&sec_map, 0).unwrap_or(LAYOUT_COMMON);
        let l_sa = host_list.layout_of_now(&sec_at, 0).unwrap_or(LAYOUT_COMMON);
        let [pa_to, pa_back] = barriers::around(&prim_at.texture, WHOLE, l_pa, ACCESS_SHADER_RESOURCE);
        let [ds_to, ds_back] = barriers::around(&dst.texture, WHOLE, l_ds, ACCESS_UNORDERED_ACCESS);
        let [pm_to, pm_back] = barriers::around(&prim_map.texture, WHOLE, l_pm, ACCESS_SHADER_RESOURCE);
        let [sm_to, sm_back] = barriers::around(&sec_map.texture, WHOLE, l_sm, ACCESS_UNORDERED_ACCESS);
        let [sa_to, sa_back] = barriers::around(&sec_at.texture, WHOLE, l_sa, ACCESS_SHADER_RESOURCE);
        barriers::record_textures(&host_list.list, &[pa_to, ds_to, pm_to, sm_to, sa_to]);

        let (scan_cpu, scan_gpu) = p.alloc_block();
        write_tex_srv(&host.device, &prim_map.texture, DXGI_FORMAT_R32_UINT, p.slot(scan_cpu, 0));
        write_tex_uav(&host.device, &sec_map.texture, DXGI_FORMAT_R32_UINT, p.slot(scan_cpu, 1));
        write_raw_buf_uav(&host.device, &p.counters, 16, p.slot(scan_cpu, 2));
        write_struct_buf_uav(&host.device, &p.work, WORK_ITEMS as u32, 8, p.slot(scan_cpu, 3));

        let (res_cpu, res_gpu) = p.alloc_block();
        write_tex_srv(&host.device, &prim_at.texture, DXGI_FORMAT_R8_UINT, p.slot(res_cpu, 0));
        write_tex_srv(&host.device, &sec_at.texture, DXGI_FORMAT_R8_UINT, p.slot(res_cpu, 1));
        write_struct_buf_srv(&host.device, &p.work, WORK_ITEMS as u32, 8, p.slot(res_cpu, 2));
        write_raw_buf_srv(&host.device, &p.counters, 16, p.slot(res_cpu, 3));
        write_tex_uav(&host.device, &dst.texture, DXGI_FORMAT_R8_UINT, p.slot(res_cpu, 4));

        let product = u32::from(sec.product);
        let scan_push = [tw, th, max_slots, prim_pitch * (ph / TILE), sec_pitch * (ah / TILE), product];
        let resolve_push = [prim_pitch, sec_pitch, dst_pitch, dw, dh, max_slots, product];
        unsafe {
            let l = &host_list.list;
            l.ResourceBarrier(&[crate::host::transition(
                &p.counters,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )]);
            l.CopyBufferRegion(&p.counters, 0, &p.zero_counters, 0, 16);
            l.ResourceBarrier(&[crate::host::transition(
                &p.counters,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            )]);
            l.SetDescriptorHeaps(&[Some(p.heap.clone())]);
            l.SetComputeRootSignature(&p.scan.root);
            l.SetPipelineState(&p.scan.pso);
            l.SetComputeRoot32BitConstants(0, 6, scan_push.as_ptr().cast(), 0);
            l.SetComputeRootDescriptorTable(1, scan_gpu);
            l.Dispatch(tw.div_ceil(SCAN_GROUP), th.div_ceil(SCAN_GROUP), 1);

            l.ResourceBarrier(&[
                uav_barrier(&p.counters),
                uav_barrier(&p.work),
                uav_barrier(&sec_map.texture),
                crate::host::transition(
                    &p.counters,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                ),
                crate::host::transition(
                    &p.work,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                ),
            ]);

            l.SetComputeRootSignature(&p.resolve.root);
            l.SetPipelineState(&p.resolve.pso);
            l.SetComputeRoot32BitConstants(0, 7, resolve_push.as_ptr().cast(), 0);
            l.SetComputeRootDescriptorTable(1, res_gpu);
            l.Dispatch(RESOLVE_GROUPS.min(max_slots), 1, 1);

            l.ResourceBarrier(&[
                crate::host::transition(
                    &p.counters,
                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
                crate::host::transition(
                    &p.work,
                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
            ]);
        }

        barriers::record_textures(&host_list.list, &[pa_back, ds_back, pm_back, sm_back, sa_back]);
        host_list.hold(Box::new((prim_at, dst, prim_map, sec_map, sec_at)));
        draw_state.after_foreign(host_list);
    });
    recorded.ok_or_else(|| "the title's list is not recording".into())
}

static FAILED: AtomicBool = AtomicBool::new(false);
static COMPOSITE_FAILED: AtomicBool = AtomicBool::new(false);

fn first_failure(flag: &AtomicBool, what: &str, why: &str) {
    if !flag.swap(true, Ordering::Relaxed) {
        tracing::warn!(%why, "RT local shadow unpack: {what}");
    }
}

/// Entry point called by `apps/larp/src/rt_local_shadows.rs`.
pub fn record_for_hook(ask: &Ask) -> Recorded {
    if let Some(sec) = &ask.secondary {
        match record_composite(ask.list, ask.packed, ask.target, sec) {
            Ok(()) => return Recorded::Composited,
            Err(why) => first_failure(&COMPOSITE_FAILED, "composite not recorded, plain unpack instead", &why),
        }
    }
    match record_unpack(ask.list, ask.packed, ask.target) {
        Ok(()) => Recorded::Unpacked,
        Err(why) => {
            first_failure(&FAILED, "not recorded", &why);
            Recorded::Nothing
        }
    }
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
