use super::*;
use crate::host;
use std::sync::OnceLock;
use windows::{
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
    core::s,
};

const SHADER: &str = include_str!("prop.hlsl");
struct Pass {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
}
impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Self> {
        let ranges = [
            D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
        ];
        let ranges = std::array::from_fn::<_, 2, _>(|i| D3D12_DESCRIPTOR_RANGE {
            RangeType: ranges[i],
            NumDescriptors: 1,
            OffsetInDescriptorsFromTableStart: i as u32,
            ..Default::default()
        });
        let root = host::root_signature_from_params(
            device,
            &[
                host::root_param_constants(0, 12),
                host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                            NumDescriptorRanges: 2,
                            pDescriptorRanges: ranges.as_ptr(),
                        },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
            ],
        )?;
        let code = host::compile(SHADER, s!("main"), s!("cs_5_1"))?;
        // SAFETY: shader bytes and borrowed root live through PSO creation.
        let pipeline = unsafe {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: code.as_ptr().cast(),
                    BytecodeLength: code.len(),
                },
                ..Default::default()
            })?
        };
        Ok(Self { root, pipeline })
    }
}

// Accept only single-sampled resources with compatible view formats. Never
// guess a view for an unfamiliar layout or a non-shader-readable depth target.
fn formats(
    depth: D3D12_RESOURCE_DESC,
    out: D3D12_RESOURCE_DESC,
    f: &Frame,
) -> Option<(DXGI_FORMAT, DXGI_FORMAT)> {
    let fits = |d: D3D12_RESOURCE_DESC, [w, h]: [u32; 2]| {
        d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
            && d.DepthOrArraySize == 1
            && d.SampleDesc.Count == 1
            && (1..=8192).contains(&w)
            && (1..=8192).contains(&h)
            && u64::from(w) <= d.Width
            && h <= d.Height
    };
    if !fits(depth, f.render)
        || !fits(out, f.upscale)
        || depth
            .Flags
            .contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
        || !out
            .Flags
            .contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
    {
        return None;
    }
    let d = match depth.Format {
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_R16_UNORM => DXGI_FORMAT_R16_UNORM,
        DXGI_FORMAT_R16_FLOAT => DXGI_FORMAT_R16_FLOAT,
        DXGI_FORMAT_R32G8X24_TYPELESS => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_R24G8_TYPELESS => DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
        _ => return None,
    };
    let c = match out.Format {
        DXGI_FORMAT_R16G16B16A16_TYPELESS | DXGI_FORMAT_R16G16B16A16_FLOAT => {
            DXGI_FORMAT_R16G16B16A16_FLOAT
        }
        DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_R11G11B10_FLOAT
        | DXGI_FORMAT_R10G10B10A2_UNORM
        | DXGI_FORMAT_R32G32B32A32_FLOAT => out.Format,
        _ => return None,
    };
    Some((d, c))
}

fn supported(device: &ID3D12Device, (depth, output): (DXGI_FORMAT, DXGI_FORMAT)) -> bool {
    let check = |format| {
        let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
            Format: format,
            ..Default::default()
        };
        // SAFETY: the query writes only the supplied structure.
        unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_FORMAT_SUPPORT,
                (&raw mut support).cast(),
                size_of_val(&support) as u32,
            )
        }
        .ok()
        .map(|()| support)
    };
    check(depth).is_some_and(|s| s.Support1.contains(D3D12_FORMAT_SUPPORT1_SHADER_LOAD))
        && check(output).is_some_and(|s| {
            s.Support1
                .contains(D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW)
                && s.Support2.contains(D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE)
        })
}

pub(super) fn draw(
    list: &HostList,
    depth: &ID3D12Resource,
    output: &ID3D12Resource,
    f: &Frame,
    mesh: &Geometry,
    shape: &Projected,
) -> Result<(), u32> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    let device = &host::host().ok_or(5u32)?.device;
    // SAFETY: both resources remain live through the dispatch.
    let (a, b) = unsafe { (depth.GetDesc(), output.GetDesc()) };
    let (d, c) = formats(a, b, f)
        .filter(|pair| supported(device, *pair))
        .ok_or_else(|| {
            static WARN: OnceLock<()> = OnceLock::new();
            WARN.get_or_init(
                || tracing::warn!(depth=?a,output=?b,"world prop: unsupported target"),
            );
            4u32
        })?;
    let pass = PASS
        .get_or_init(|| {
            Pass::new(device)
                .map_err(|e| tracing::warn!(%e,"world prop: pipeline creation failed"))
                .ok()
        })
        .as_ref()
        .ok_or(5u32)?;
    let indices = shape.vertices.len() * 32;
    let texture = indices + shape.triangles.len() * 16;
    // The command list owns this allocation through retirement. Do not reuse
    // persistent mapped buffers or descriptor slots across frames in flight.
    let (addr, data) = list
        .scratch((texture + mesh.rgba.len()) as u64)
        .ok_or(5u32)?;
    let constants = [
        shape.origin[0],
        shape.origin[1],
        f.upscale[0],
        f.upscale[1],
        f.render[0],
        f.render[1],
        mesh.size[0],
        mesh.size[1],
        indices as u32,
        texture as u32,
        shape.triangles.len() as u32,
        u32::from(f.inverted) | (u32::from(f.hdr) << 1),
    ];
    let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: d,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: c,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV::default(),
        },
    };
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    // SAFETY: sizes match the bounded tightly packed arrays, and the new heap
    // is retained by this list. Depth and output are already in non-pixel SRV
    // and UAV layouts respectively. Order UAV writes around the compute pass.
    unsafe {
        std::ptr::copy_nonoverlapping(shape.vertices.as_ptr().cast(), data, indices);
        std::ptr::copy_nonoverlapping(
            shape.triangles.as_ptr().cast(),
            data.add(indices),
            texture - indices,
        );
        std::ptr::copy_nonoverlapping(mesh.rgba.as_ptr(), data.add(texture), mesh.rgba.len());
        let heap: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: 2,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .map_err(|_| 5u32)?;
        let mut cpu = heap.GetCPUDescriptorHandleForHeapStart();
        device.CreateShaderResourceView(depth, Some(&srv), cpu);
        cpu.ptr += device.GetDescriptorHandleIncrementSize(kind) as usize;
        device.CreateUnorderedAccessView(output, None::<&ID3D12Resource>, Some(&uav), cpu);
        let l = &list.list;
        let table = heap.GetGPUDescriptorHandleForHeapStart();
        list.hold(Box::new(heap.clone()));
        l.ResourceBarrier(&[host::uav_barrier_for(output)]);
        l.SetDescriptorHeaps(&[Some(heap)]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(&pass.pipeline);
        l.SetComputeRoot32BitConstants(0, 12, constants.as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, addr);
        l.SetComputeRootDescriptorTable(2, table);
        l.Dispatch(shape.groups[0], shape.groups[1], 1);
        l.ResourceBarrier(&[host::uav_barrier_for(output)]);
    }
    Ok(())
}

#[cfg(test)]
#[path = "warp.rs"]
mod warp;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compile_tiled_depth_rasterizer() {
        assert!(
            !host::compile(SHADER, s!("main"), s!("cs_5_1"))
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn reject_incompatible_depth_or_output_before_recording() {
        let f = Frame {
            render: [640, 480],
            upscale: [1280, 960],
            planes: [0.1, 1000.],
            fov: 1.,
            inverted: true,
            hdr: true,
        };
        let mut d = D3D12_RESOURCE_DESC {
            Width: 1280,
            Height: 960,
            DepthOrArraySize: 1,
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Format: DXGI_FORMAT_R32_TYPELESS,
            ..Default::default()
        };
        d.SampleDesc.Count = 1;
        let out = D3D12_RESOURCE_DESC {
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..d
        };
        assert_eq!(
            formats(d, out, &f),
            Some((DXGI_FORMAT_R32_FLOAT, out.Format))
        );
        assert!(formats(d, d, &f).is_none());
        d.SampleDesc.Count = 2;
        assert!(formats(d, out, &f).is_none());
        d.SampleDesc.Count = 1;
        d.Width = 32;
        assert!(formats(d, out, &f).is_none());
    }
}
