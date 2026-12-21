# Shader preparation and frame times

Use **F9** to compare frame times in the same scene. Keep the resolution, camera, console profile, driver settings and frame generation state fixed. Compare warm runs with other warm runs. See [how to measure a change](development/performance.md) for repeatable comparisons.

## Shader preparation

Open **Settings → Advanced → Shader preparation** or use `vodka.exe prepare-shaders` from the runtime directory. The share package also includes `prepare-shaders.cmd`.

| Mode | Work before launch | Command-line option |
| --- | --- | --- |
| Full | Translates shaders and prepares pipelines. Launcher default. | `--prepare-mode full` or `--pipelines` |
| Balanced | Prepares compute shaders and graphics shaders used by previous draws. | `--prepare-mode balanced` |
| Fast | Translates shaders only. Command-line default. | `--prepare-mode fast` |

Use only one mode selector. For a full preparation pass, open PowerShell beside `vodka.exe` and run the following.

```powershell
$gameDir = Read-Host 'Folder containing the game executable'
.\vodka.exe prepare-shaders $gameDir --pipelines
```

Keep the shader cache across updates. The active cache directory holds generated translations and pipeline data. The `shader-replace/` folder contains files that ship with a specific build. Keep that folder paired with its runtime.

Compatible translations can be reused when the GPU profile, settings and verified shader table match. The first launch can take longer while the runtime refreshes the pipeline manifest. It loads previously used pipelines and shadow casters while enough RAM and Windows commit space remain. See [shader cache compatibility](development/shader-cache.md).

## Diagnosing long frames

The log reports frame intervals of 65 ms or more after startup. Search for `hitch: frame interval` and `DLSS frame generation: paused`. Times are in milliseconds. The preparation, wait and presentation counters can overlap, so adding them can overstate the delay.

Each hitch report shows the time and volume of data copied from the game's memory during preparation (`copies_ms`, `copies_mb`). `copyback_ms` measures time spent comparing and copying results back, and `copyback_mb` counts the data that changed. Both pairs measure activity between consecutive presents. Worker activity can cross frame boundaries, so compare several reports from the same view before attributing a slowdown to copying or streaming.

Optional environment variables for troubleshooting are listed below. Restart the game after changing one.

| Variable | Effect |
| --- | --- |
| `LARP_HITCH_MS=100` | Log frames of 100 ms or longer. Set to `0` to disable these reports. |
| `LARP_HOST_RAM_FLOOR_MB=768` | Skip new optional GPU copies when free system memory drops below 768 MiB. Off by default. Host copies may take more memory and run slower. |
| `LARP_THIN_PRIORITY=normal` | Restore the previous translator thread priority and Windows power policy. |
| `LARP_THIN_PRIORITY=normal-unthrottled` | Keep translator threads at normal priority while requesting the same Windows power policy as the default demand mode. Use this to test priority inheritance separately from power throttling. |
| `LARP_REFLEX_CPU_SLEEP=always` | Let Reflex delay every game tick when it runs directly through the NVIDIA driver. By default (`auto`), VODKA skips that delay and pauses the driver's low latency mode while the processor limits the frame rate and the driver reports idle GPU time, and restores both when the GPU becomes the limit or the driver gives no report. `never` also skips it when the GPU is the limit. Frame generation keeps the delay in every mode. Has no effect when Reflex runs through Streamline. See [which Reflex setting applies](#which-reflex-setting-applies). |
| `LARP_BG_ECORES=0` | Disable background efficiency-core placement on hybrid CPUs. |
| `LARP_ADAPTIVE_MIP_LIMITS=1` | Experimental. Allow up to four times as many texture requests per frame after two slow frames. Keeps the game's page budget and returns to normal under RAM or VRAM pressure. Off by default. |
| `LARP_IN_WORLD_PIPELINE_WORKERS=2` | Limit pipeline workers after startup to two, capped by the startup worker count. |
| `LARP_LAZY_PIPELINES=1` | Skip replay of the full pipeline list. Compute, bake, cull and previously used graphics pipelines still load at startup. Leave Lazy Pipeline Compilation off for the smoothest first visit to a scene. |
| `LARP_PIPELINE_BANNER=startup` | Show compilation progress only during startup. The launcher's hide option still takes precedence. |
| `LARP_KEEP_GRAPHICS_PIPELINES=base` | Keep extra base pipelines in RAM. `all` adds quad variants. Both can increase startup time and memory use. Extra retention stops below 4 GiB of physical or commit headroom. Leave unset for selective preloading. |
| `LARP_RR_PREWARM_SR=0` | Skip early creation of the fallback upscaler on high-memory GPUs. |
| `LARP_DLSS_KEEP_SR=1` | Keep Super Resolution resident alongside Ray Reconstruction on all GPUs. By default, GPUs under 10 GiB DXGI budget (or with under 1 GiB headroom) release idle Super Resolution after 3 s of clean Ray Reconstruction to avoid duplicate VRAM use, with a 15 s backoff if the game alternates rapidly. Set `=0` to always release on any GPU. |

### Which Reflex setting applies

Before each game tick, the first rule that matches decides whether Reflex may delay it. Frame markers continue whenever Reflex is on.

1. **Reflex off.** There is no delay and there are no markers. DLSS Frame Generation turns Reflex on. XeSS Frame Generation pauses Reflex unless `LARP_REFLEX_WITH_XEFG=1` is set.
2. **Reflex through Streamline.** The log shows `Reflex: through Streamline`. `LARP_REFLEX_CPU_SLEEP` has no effect.
   1. `LARP_SL_REFLEX_SLEEP=1` always allows the delay and `LARP_SL_REFLEX_SLEEP=0` always skips it.
   2. A frame limit set by `LARP_SL_REFLEX_LIMIT` keeps the delay.
   3. The delay is skipped while DLSS Frame Generation runs with MFG Unlocker or DLSS INT8. It stays on in all other cases, including native DLSS Frame Generation.
3. **Reflex runs directly through the NVIDIA driver.** Frame generation that is requested or running keeps the delay, whatever `LARP_REFLEX_CPU_SLEEP` says. Otherwise `always`, `never` or `auto` decides. `LARP_SL_REFLEX_SLEEP` and `LARP_SL_REFLEX_LIMIT` have no effect.

Scheduling, pipeline retention and long-frame diagnostics incorporate work from [recompdev/Tequila v0.1.0](https://github.com/recompdev/tequila/tree/b1bafc74a939a183e36f98b175cb277c15a50b1f) under the GNU GPL.

## Earlier benchmarks

[Historical upstream measurements](upstream-benchmarks.md) document VODKA v0.2.2 through v0.4.0. They predate Six VODKA. Use a fresh comparison on your own hardware to assess this fork.

[Back to Six VODKA](../README.md)
