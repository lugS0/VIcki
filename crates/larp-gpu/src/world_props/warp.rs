//! An off-screen software device exercises the actual compute shader and root
//! signature. No title, host singleton or physical graphics adapter required.
use super::*;
use crate::host::transition;
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct3D::D3D_FEATURE_LEVEL_11_0,
        Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4},
    },
};

#[test]
fn synthetic_mesh_is_occluded_by_real_depth_in_both_directions() -> windows::core::Result<()> {
    // SAFETY: the queue, descriptors and all resources live past the fence,
    // and buffer offsets match the tightly packed shader load layout.
    unsafe {
        let Ok(adapter) =
            CreateDXGIFactory1::<IDXGIFactory4>().and_then(|f| f.EnumWarpAdapter::<IDXGIAdapter>())
        else {
            eprintln!("no WARP adapter: skipped");
            return Ok(());
        };
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device)?;
        let device = device.unwrap();
        let pass = Pass::new(&device)?;
        let depth_format = DXGI_FORMAT_R32_FLOAT;
        let color_format = DXGI_FORMAT_R8G8B8A8_UNORM;
        assert!(supported(&device, (depth_format, color_format)));
        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
        let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
        let heap = |ty, flags| -> windows::core::Result<ID3D12DescriptorHeap> {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: ty,
                NumDescriptors: 2,
                Flags: flags,
                NodeMask: 0,
            })
        };
        let targets = heap(
            D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
        )?;
        let views = heap(
            D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
        )?;
        let handle = |h: &ID3D12DescriptorHeap, n: usize| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: h.GetCPUDescriptorHandleForHeapStart().ptr
                + n * device.GetDescriptorHandleIncrementSize(h.GetDesc().Type) as usize,
        };
        let resource = |heap, desc, state| -> windows::core::Result<ID3D12Resource> {
            let mut r = None;
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES {
                    Type: heap,
                    ..Default::default()
                },
                D3D12_HEAP_FLAG_NONE,
                &desc,
                state,
                None,
                &mut r,
            )?;
            Ok(r.unwrap())
        };
        let buffer = |size| D3D12_RESOURCE_DESC {
            Flags: D3D12_RESOURCE_FLAG_NONE,
            ..crate::poolheap::buffer_desc(size)
        };
        let rt = D3D12_RESOURCE_STATE_RENDER_TARGET;
        let texture = |format, flags| {
            resource(
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: 3,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | flags,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    ..Default::default()
                },
                rt,
            )
        };
        let depth = texture(depth_format, D3D12_RESOURCE_FLAG_NONE)?;
        let color = texture(color_format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)?;
        device.CreateRenderTargetView(&depth, None, handle(&targets, 0));
        device.CreateRenderTargetView(&color, None, handle(&targets, 1));
        device.CreateShaderResourceView(&depth, None, handle(&views, 0));
        device.CreateUnorderedAccessView(&color, None::<&ID3D12Resource>, None, handle(&views, 1));

        // z = 0.5. The triangle covers the first two pixel centres, sampling
        // the first texel. The bright green second texel must never leak in.
        // Only the last triangle has area. In both depth conventions,
        // ignoring the second group of faces must fail the pixel check.
        let count = (MAX_INDICES / 3) as u32;
        let texture_offset = 96 + count * 16;
        let upload = resource(
            D3D12_HEAP_TYPE_UPLOAD,
            buffer(u64::from(texture_offset + 8)),
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        let mut bytes = std::ptr::null_mut();
        upload.Map(0, None, Some(&mut bytes))?;
        let mut p = bytes.cast::<f32>();
        for (x, y) in [(0., 0.), (2.5, 0.), (0., 2.)] {
            let vertex = [x, y, 0.5, 1., 0., 0., 0., 0.];
            std::ptr::copy_nonoverlapping(vertex.as_ptr(), p, 8);
            p = p.add(8);
        }
        let padding = (count as usize - 1) * 4;
        std::ptr::write_bytes(p, 0, padding);
        p = p.add(padding);
        let indices_texture = [0, 1, 2, 1.0f32.to_bits(), 0xff0000ff, 0xff00ff00];
        std::ptr::copy_nonoverlapping(indices_texture.as_ptr(), p.cast(), 6);
        upload.Unmap(0, None);
        let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut size = 0;
        device.GetCopyableFootprints(
            &color.GetDesc(),
            0,
            1,
            0,
            Some(&mut footprint),
            None,
            None,
            Some(&mut size),
        );
        let readback = resource(
            D3D12_HEAP_TYPE_READBACK,
            buffer(size),
            D3D12_RESOURCE_STATE_COPY_DEST,
        )?;
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let copy = D3D12_RESOURCE_STATE_COPY_SOURCE;
        for inverted in [0u32, 1] {
            alloc.Reset()?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, kind, &alloc, None)?;
            list.ClearRenderTargetView(handle(&targets, 0), &[0.25; 4], None);
            list.ClearRenderTargetView(
                handle(&targets, 0),
                &[0.75; 4],
                Some(&[RECT {
                    left: 1,
                    top: 0,
                    right: 2,
                    bottom: 1,
                }]),
            );
            list.ClearRenderTargetView(handle(&targets, 1), &[0., 0., 1., 1.], None);
            list.ResourceBarrier(&[transition(&depth, rt, read), transition(&color, rt, write)]);
            let params = [0, 0, 3, 1, 3, 1, 2, 1, 96, texture_offset, count, inverted];
            list.SetDescriptorHeaps(&[Some(views.clone())]);
            list.SetComputeRootSignature(&pass.root);
            list.SetPipelineState(&pass.pipeline);
            list.SetComputeRoot32BitConstants(0, 12, params.as_ptr().cast(), 0);
            list.SetComputeRootShaderResourceView(1, upload.GetGPUVirtualAddress());
            list.SetComputeRootDescriptorTable(2, views.GetGPUDescriptorHandleForHeapStart());
            list.Dispatch(1, 1, 1);
            list.ResourceBarrier(&[
                transition(&color, write, copy),
                transition(&depth, read, rt),
            ]);
            let dst = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&readback),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: footprint,
                },
            };
            let src = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&color),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    SubresourceIndex: 0,
                },
            };
            list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
            list.ResourceBarrier(&[transition(&color, copy, rt)]);
            list.Close()?;
            queue.ExecuteCommandLists(&[Some(list.cast()?)]);
            let signal = 1 + u64::from(inverted);
            queue.Signal(&fence, signal)?;
            fence.SetEventOnCompletion(signal, Default::default())?;
            assert_eq!(fence.GetCompletedValue(), signal);
            let mut data = std::ptr::null_mut();
            readback.Map(0, None, Some(&mut data))?;
            let actual = data.cast::<[u32; 3]>().read();
            readback.Unmap(0, Some(&D3D12_RANGE::default()));
            let mut expected = [0xffff0000; 3];
            expected[1 - inverted as usize] = 0xff0000ff;
            assert_eq!(actual, expected);
        }
    }
    Ok(())
}
