# Portwatch Port Decisions (Dropped, Deferred, and Scoped Items)

- **Branch:** `feat/portwatch-perf-fidelity`
- **Base:** `merge/v0.9.0` (`5d17fc3`, VIcki `pre-rename development branch` + upstream `skuza-oss/vodka` `v0.9.0`), plus upstream `vodka v0.9.1` (`b97d1a94`) and `v0.9.2` (`330ec304`, merge commit `dc04df4a`) merged into `feat/portwatch-perf-fidelity`
- **Reference distros evaluated:**
  - `PengVIn 0.3.1` (`rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b` — Linux + AMD Vulkan/RADV)
  - `larp-more-better v0.8.1` (`github.com/larp-more-better/larp-more-better` — Windows D3D12)
  - `victory-bogdy-engine V2.7.0` (`rad:zAcnoYcDAjaT2pVwiEwrtdHZ2DRk` — Windows D3D12, AMD primary)

This document records every commit/feature that was **dropped**, **deferred**, **superseded**, or **scoped down** during the `merge/v0.9.0` and `feat/portwatch-perf-fidelity` passes, along with the exact reason.

---

## 1. Deferred for Parallel Work / Repo Conflicts

| Feature / Module | Source | Reason |
|---|---|---|
| `BOGDY_ASYNC_SAVES` (`xgamesave.rs`) | `victory-bogdy-engine` | **Deferred until post-merge** to avoid merge conflicts with active parallel mod-saves work (`xgamesave.rs`, `slot_trace.rs`, `mod_saves.rs`) on `pre-rename development branch`. |
| `larp-weather` | `larp-more-better` | Conflicts with VIckiMOD Core weather mod and `apps/larp/src/weather.rs` / `weather/clock.rs`. |

---

## 2. Dropped: Already Superseded or Present in Upstream `vodka v0.9.0`

| Feature / Module | Source | Reason |
|---|---|---|
| `LARP_RT_FAST_READ` | `larp-more-better` | VEH fast reads are already present in `v0.9.0`. Only the tightened `< 0x1_0000` low-address guards and batched `post_asks` read were ported (`88d6f1b`). |
| Beer Raw Reflections (`LARP_RR_RAW`, PR #5285) | `larp-more-better` / Upstream | **Included natively via upstream `vodka v0.9.1` (`b97d1a94`).** |
| `cardwait.rs` `Stopwatch` suspend/resume tolerance | `larp-more-better` | Superseded by `v0.9.1`'s native `Stood::GAP` + queue hang diagnostics (`Awaited`/`Place`/`report`). |
| `LARP_BARRIERS_SORTED_RT` | `larp-more-better` | Superseded by `v0.9.0`'s barrier range tracking. |
| `LARP_V2_BIND_DEDUP` (`list/v2_bind.rs`) | `larp-more-better` | Superseded by `v0.9.0`'s native `Sent` (inline 64-slot arrays, bitmask `valid`/`dirty`, 4-tuple epochs, partial-span root-constant diffing, `host_topology` dedup, `same_target_views` OM dedup). |
| `LARP_DESC_BATCH_32` | `larp-more-better` | Superseded — `v0.9.0` already calls `read_records_table_batch[_uninit]` and `read_records_handles[_uninit]` unconditionally across descriptor paths (plus `LARP_DESCRIPTOR_SINGLE_PASS` and `LARP_DESCRIPTOR_COARSE_STRIPES`). |
| `LARP_CARD_POOL` (`card_pool.rs`) | `larp-more-better` | Redundant with `v0.9.0`'s `heaps::Kind::Card`. The one remaining small committed-buffer site (`card_make_before`) was routed through `heaps::buffer(..., Kind::Card, ...)` in `b816863`. |
| `BOGDY_CONST_BARRIER_MERGE` | `victory-bogdy-engine` | Superseded by `v0.9.0` barrier merging. |
| `BOGDY_IDLE_SCRATCH_FREE` | `victory-bogdy-engine` | Superseded by `v0.9.0` scratch-pool management. |
| `BOGDY_COPY_SLAB_REUSE` | `victory-bogdy-engine` | Superseded by `v0.9.0` copy-slab reuse. |
| `BOGDY_AMD_NIGHT_BARRIER` | `victory-bogdy-engine` | Superseded by `v0.9.0` `#4360` night-window barrier. |
| `canonical_f32_bits` | `PengVIn` | Already present in `v0.9.0`. |
| `RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES` | `PengVIn` / `larp-more-better` | Already present in `v0.9.0`. |
| `XeSS 3.0.2` | Upstream | Already included in `v0.9.0`. |
| `recorded.rs` (64-shard command tracking), `texture_heap.rs`, `residency.rs` | `PengVIn` | Superseded / covered by `v0.9.0`'s D3D12 architecture (`texheap.rs`, `residency.rs`, `HostList`). |

---

## 3. Dropped: Regressions or Windows/DX12 Architectural Incompatibility

| Feature / Module | Source | Reason |
|---|---|---|
| `larp-recomp` | `larp-more-better` | Dropped due to a measured `+0.39 ms` frame-time regression. |
| `constant_heap.rs` (256 MiB overflow tail at `+0x1e8645f`) | `PengVIn` | Not drop-in portable to Windows/DX12. See **Future Quality / Architecture Tasks** below for the redesign notes. |
| Custom Mesa/kernel patches (`patches/mesa.patch`, `patches/linux-pv/`, `patches/dlssg-amd-scalar-mma.patch`) | `PengVIn` | Linux + AMD RDNA / RADV only; cannot run on Windows D3D12. Tracked in **Future Project Backlog: Linux-Specific Improvements**. |
| Linux OS primitives (`futex`, `fault`, `watchpoint`, `drm`, `mmap`) | `PengVIn` | Linux-only (`crates/pengvin-linux`). Tracked in **Future Project Backlog: Linux-Specific Improvements**. |
| `VK_EXT_descriptor_buffer`, GFX10 → SPIR-V lowering, GPU `retile.comp`, identity-mapped sparse `VkBuffer` host RT (`create_as_in_place`) | `PengVIn` | Structural Vulkan/RADV backend differences; not portable to D3D12. Tracked in **Future Project Backlog: Linux-Specific Improvements**. |

---

## 4. Dropped: Hook / Symbol Collisions with Existing VODKA Subsystems

| Feature / Module | Source | Reason |
|---|---|---|
| `vehicle_pool.rs` | `PengVIn` | Duplicates existing `hooks::range_allocator`. |
| `x3d_fixes::job_contexts` | `PengVIn` | Conflicts with `batch_contexts.rs` (`x3d_fixes` #2–#4 were ported in `c856998`). |
| `at_pool::grow` | `PengVIn` | Conflicts with `record_room.rs`. |
| `hdr_calibration.rs` | `PengVIn` | Conflicts with `settings_updated` under `--features diagnostics`. |

---

## 5. Dropped / Scoped Down: High Divergence or Partial Ports

| Feature / Module | Source | Decision & Reason |
|---|---|---|
| `LARP_BIND_PLAN` | `larp-more-better` | **Replaced (VODKA-native).** LMB's direct `BindPlan` was dropped due to LMB-only emit coupling (`promo_cbvs`, `flat_tables`, `static_views`, `StoreProvenance`) vs `v0.9.0`'s `Arc<Plan>` + `InlinePlan`/`BundlePlan`. Replaced with a clean VODKA-native precomputed `UserDataStep` plan on `Arc<Plan>` in `8a3200f`. |
| `BOGDY_EMPTY_HEAP_RELEASE_S` | `victory-bogdy-engine` | **Deferred.** High overlap/divergence with `v0.9.0`'s `trim_idle_card_spare()` + `host::release_queue()`; `v0.9.0` also has no `Kind::Zeroed` or `WORLD_AT`. Tracked in **AMD-Specific Improvements**. |
| Full `BOGDY_TEX_KEEP_HOT` (`KeepRecent`, `HeldBytes`, `cardmem::guard_step`, `crate::ladder`) | `victory-bogdy-engine` | **Scoped down.** High divergence with `v0.9.0`'s `kept_budget()` + `LARP_KEPT_HOLES_CREDIT`. Only the pure eviction-order core (`HOT_BIT`, `Stored.reuses`, `Ghosts` 2Q list) was ported (`39a1989`). |
| Direct `bogdy-contract` crate | `victory-bogdy-engine` | **Replaced.** Relies on Bogdy V2.5–V2.7 vendor tables and PowerShell scripts not present in `vodka`. Replaced with a slim zero-GPU contract test at `crates/larp-gpu/tests/manifest_contract.rs` (`ac23ad6`). |
| `framecsv.rs` full CSV writer + `HITCH_PSO_BLOB` slot 12 | `victory-bogdy-engine` | **Partially ported.** `hitchcpu.rs` was ported and `LARP_FRAME_CSV` / `LARP_FRAME_BREAKDOWN` are registered in `manifest.rs::RUNTIME_ONLY` (`54c813a`). The background CSV writer thread and `HITCH_PSO_BLOB` slot 12 are tracked in **AMD-Specific Improvements**. |
| `hangring::note_list` + `ownedslab.rs`/`sparse.rs` `note_freed` | `victory-bogdy-engine` | **Partially ported.** `hangring.rs`, `RETIRE_RING`, `FREES`, `heaps.rs::release` `note_freed`, and `drain_held()` on `heaps.rs::grow()` failure are wired (`87746ee`). `note_list` call site and `ownedslab.rs`/`sparse.rs` producers were left minimal. |
| PengVIn shader IR & precision passes (`mem2reg`, `gvn`, `dead_code`, `simplify`, `exact`, `execflow`, `rounding`, `fp_clean`, `float_mode`, `fuse_waterfalls`) | `PengVIn` | **Dropped.** General passes are already covered natively by `larp-shader`'s SSA/DXIL pipeline, `fp_clean`/`float_mode` are Vulkan-only FTZ workarounds, and any edit to `crates/larp-shader/src/` invalidates the entire warm shader cache (`SOURCES_DIGEST`). |
| PengVIn `host_rt/` core (`pool`, `blocks`, `kernels`, `remap` hash table, `near`, `parts`) | `PengVIn` | **Dropped (Vulkan/RADV-only).** `larp-gpu/src/rt.rs` already covers D3D12 RTAS; the one portable defensive fix (TLAS 3×4 transform `validTransform` sanitization from `remap.comp`) was ported in `8de6efc`. |

---

## 6. Future Quality / Architecture Tasks

This item is **worth keeping as a dedicated follow-up quality/architecture task** (too large or invasive for the Portwatch cherry-pick pass):

1. **DX12 `constant_heap` Overflow Redesign (`PengVIn` `constant_heap.rs`):**
   - Patching `+0x1e8645f` with an unmapped 256 MiB tail currently breaks `regions::in_graphics_heap()` (demoting the ~441 MiB constant buffer to `Plan::Mirrored`), triggers `titleviews::shown` refusal (`NOT_FED = true`), causes `heapfeed::fill` to zero region 3 on fault, adds +256 MiB committed VRAM in `Shadow::fed_copy`, and risks blowing `LOW4G_CUSHION` (`[512, 384, 256]` MiB).
   - A clean DX12 port needs an explicit virtual-reservation / region-aware overflow table that stays compatible with `regions`, `titleviews`, `heapfeed`, and `LOW4G_CUSHION`.

---

## 7. Future Project Backlogs

### Linux-Specific Improvements (for a future Linux/Vulkan/Proton pass)
- `PengVIn` custom Mesa/RADV/kernel patches (`patches/mesa.patch`, `patches/linux-pv/`, `patches/dlssg-amd-scalar-mma.patch`).
- `VK_EXT_descriptor_buffer` fast descriptor path.
- Linux OS primitives (`futex`, `fault`, `watchpoint`, `drm`, `mmap` from `crates/pengvin-linux`).
- GPU `retile.comp` compute detiling path.
- Identity-mapped sparse `VkBuffer` host RT (`create_as_in_place`).
- GFX10 → SPIR-V lowering optimizations and `fp_clean`/`float_mode` FTZ workarounds.
- Wine/Proton runtime parity notes (e.g., `LARP_GPU_SPAN` disabled under Wine, `SamplerPriming::WinePipelines`).

### AMD-Specific Improvements (for a future AMD optimization pass)
- RDNA2/3/4 wave64 and driver-level policy tuning.
- `BOGDY_EMPTY_HEAP_RELEASE_S` (reconciled with `trim_idle_card_spare()` + `host::release_queue()`).
- `BOGDY_SKIP_EMPTY_DRAWS` (`emptywork.rs` zero-vertex/zero-instance skip on AMD).
- `BOGDY_FSR_VERSION` explicit provider version override hook in `ffx.rs`.
- `fsr_exposure.rs` / `fsr_masks.rs` reactive & exposure mask tuning.
- `fsrcheck.rs` runtime diagnostics and counter reporting.
- Full `framecsv.rs` background CSV writer thread + `HITCH_PSO_BLOB` slot 12 profiling.

---

## 8. Quick Reference: What *Was* Ported (`5d17fc3..HEAD`)

- **Initial shortlist + Tier 1 (15 commits, `d71bcb4..c445edf`):** `KeyHasher`/`FastMap`, `LARP_IDLE_BACKOFF`, `LARP_MIP_BIAS_SANITIZE`, `LARP_D16_BIAS`, `LARP_EMPTY_LIST_FAST`, RT fast-read guards + batched `post_asks`, `LARP_RETIRE_HOLD`, `larp-loader` helpers, RDNA2 unfused `v_mac`/`v_mad` fix, suspend/resume watchdog + `ResizeBuffers` retry cap, DirectStorage `catch_unwind` + tree tessellation default off, `LARP_HIRES_SLEEP`, `LARP_JOIN_WAKE`, `LARP_WATER_DISTURBER_ORDER`, `LARP_CHILD_GUARD`, `LARP_RECSET_GUARD`.
- **Tier 2 (11 commits, `b816863..ac23ad6`):** `LARP_RT_PREBUILD_MEMO` default on + `card_make_before` suballoc, `LARP_FAST_HEAP_TABLES`, `LARP_PLANE_MAIN_HEAP`, `LARP_RT_LIVE_CHUNKED`, `LARP_CARD_HEAP_AHEAD`, `LARP_TEX_KEEP_HOT` + `LARP_KEPT_GHOSTS` (pure eviction order), `LARP_LARGE_PAGES` + `LARP_GUEST_LARGE_PAGES`, `hangring.rs` + `note_freed` + `drain_held()`, `hitchcpu.rs` + profiler switch registration, `LARP_GPU_SPAN` (`host/framespan.rs`), `manifest_contract.rs` + unused import cleanup.
- **Tier 3 (12 commits, `95759f3..2b37931`):**
  - `95759f3`: `larp_loader::jump_stub` NX/DEP fix (`PAGE_EXECUTE_READ` + `FlushInstructionCache`) + `absolute_jump`
  - `8a3200f`: VODKA-native `UserDataStep` `LARP_BIND_PLAN`
  - `8de6efc`: `rt::INSTANCES` degenerate/non-finite 3×4 transform sanitization
  - `43b8122`: `hair.rs` (`LARP_HAIR_TILE_SHADOWS`) + `glass_scene.rs` (`LARP_GLASS_SCENE_FIX`) + `job_workers.rs` (`LARP_JOB_WORKER_IDLE_FIX`)
  - `21f3a0c`: `cull_area.rs` (`LARP_CULL_AREA_F64`) + `phone_exposure.rs` (`LARP_PHONE_EXPOSURE_FIX`)
  - `15c0feb`: `tupdate.rs` (`LARP_TUPDATE_PATCHES`) + `spin_fixes.rs` (`LARP_SPIN_FIXES`)
  - `7d36820`: `loading_draw.rs` (`LARP_DEFER_LOADING_DRAW`) + `entity_components.rs` (`LARP_ENTITY_COMPONENT_GUARDS`)
  - `c856998`: `x3d_fixes.rs` (#2–#4 crash guards, `LARP_X3D_FIXES`, Windows `CRITICAL_SECTION`)
  - `ec735fc`: reconciled all 13 missing `v0.9.0` F10 menu rows in `settings/menu/catalog.rs`
  - `6eac30d` + `0cedf9b`: RT local shadows unpack/composite HLSL compute shaders, real D3D12 compute dispatch, and title hooks (`LARP_RT_LOCAL_SHADOWS_COMPOSITE`)
  - `2b37931`: RDNA 4 FSR frame generation swap-chain proxy and hudless capture (`LARP_FSR_FG_PROXY`, `LARP_FSR_FG_PROXY_HUDLESS`, `LARP_FSR_FG_PACING_TUNING`, `LARP_FSR_HUDLESS`)
- **Upstream `vodka v0.9.2` (`dc04df4a`):** 2-parent merge of `v0.9.2` (`330ec304`) with two-stage flat FPS limiter/pacer, low-memory reservation, NVIDIA+Wine raw reflections stability, DLSS SR/RR split presets, display/window placement, and dual-channel RAM warning while preserving `pre-rename development branch` native KBM/DualSense/VIckiMOD.
- **`gamingwithhomie/larp` Audit & Ports:**
  - **Ported:** `#5559` (`37cda4e6`, native `insertq` SSE2 thunking, `LARP_PATCH_INSERTQ`), `#5576` (`709ed7bd`, `twin_copy_indices` subresource range clamp).
  - **Skipped:** `#5575` (`abc.rs` `byte & 0xfc != 0` already present), `#5577` (`xma.rs` has no `Decoder::resume`), `#5572` (`xgamesave` test isolation).
  - **Deferred (follow-up audit):** `#5561` (`shadow.rs` `CARDED`), `#5567` (`replay.rs` bounds), `#5573` (`allocators.rs` thread-affine pool; adapt for 3 kinds + `RETIRE_AFTER_WINE` + `carriers`), `#5584` (`agility.rs` PE export bounds), `#5591` (`wcheap.rs` write-lock balance).

## Integration with VIcki

The VIcki launcher keeps manual updates on the fork. For benchmarking on
Windows, place `virage-v0.7.3.post1-win-x64.zip` under `benchmark-tools`
beside the launcher. The launcher checks the archive's SHA-256 before
extracting it. It can reuse a complete local installation. The benchmark
uses a separate data directory and loads only its own mod directory.

### Cache impact at merge

The port changes multiply and add lowering in the translator and sanitizes
static sampler LOD bias. The inherited translation manifest predates those
changes. All 184 shipped replacement files matched their expected digests
with the pinned DXC, but the translator and static sampler source snapshots
in `v072_cache_compat` differ. Keep the existing checks until the output
changes have been measured.

Before packaging, follow the [shader cache procedure](../development/shader-cache.md).
Generate checked translation tables with a release host, compare each
vendor's digests, rebuild and run `vicki.exe shader-key`. Verify preparation
and a separate warm restart on a copied profile. Preserve the player's caches.
