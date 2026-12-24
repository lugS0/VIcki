# <img src="launcher/public/brand/vicki.svg" width="48" alt=""> VIcki

[![ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/N2S02CUQ60)

VIcki runs the Xbox Series version of the game on Windows x64. This independent fork of the **VODKA** compatibility layer adds native PC controls, USB DualSense support and interfaces for mods to replace assets as the game loads them.

**You can play without mods.** The public Windows package includes the launcher, runtime and replacement shaders. The launcher downloads recommended components on first use. [VIckiMOD](https://github.com/lugS0/VIckiMOD) is a separate project with optional gameplay plugins.

[Windows](#install-on-windows) · [Linux](#install-on-linux-experimental) · [Add VIckiMOD](#add-vickimod) · [Guides](#guides) · [Build from source](#build-from-source)

> [!IMPORTANT]
> You need your own copy of the game, including the original executable and assets. Neither this repository nor the standard VIcki package includes game files. This project is independent of the game's developer and publisher.

## What changes in this fork?

| Area | Changes in VIcki |
| --- | --- |
| Keyboard and mouse | Bind keys directly to game actions, see prompts for the active input and edit bindings from the launcher or the **F10** menu. |
| Controllers | Use the DualSense speaker, adaptive triggers and haptic feedback over USB. |
| Native mods | Let plugins supply replacement textures, streamed models, metadata and text while leaving the original game archives intact. |
| Performance | The runtime adjusts thread scheduling on multi-chip CPUs and includes optimizations for audio decoding and rendering. |
| Portable setup | Start with the VIcki PC keymap, a matched launcher and runtime, and clean settings. Updates are manual. |

## Compatibility

| Component | Target |
| --- | --- |
| Game | Xbox Series build `1.0.2.1` |
| VIcki | See [version.toml](version.toml) for the current development version and [the changelog](CHANGELOG.md) for release notes. |
| VODKA base | `v0.9.2` with the changes on `main` |
| Windows | Windows 10 or 11 x64, the primary platform |
| CPU | x86-64-v3 with AVX2 |
| GPU | NVIDIA RTX or AMD Radeon RX 6000 series or newer, with at least 8 GB of VRAM and a [compatible Direct3D 12 driver](docs/installation.md#hardware-and-drivers) |
| Linux | Experimental via [Proton or Wine](linux/README.md) |
| macOS | Planned. No playable build is available. |

Radeon support is experimental. Start with frame generation and FSR off. See [graphics settings](docs/graphics.md) for known limitations.

## Install on Windows

1. Look for the Windows ZIP on the [VIcki releases page](https://github.com/lugS0/VIcki/releases). If there is no compatible archive yet, [build from source](#build-from-source).
2. Extract the archive into a new, writable location outside the game directory. Keep `vicki.exe`, `vicki-launcher.exe` and `shader-replace/` together.
3. Open `vicki-launcher.exe` and select the folder containing `game_scarlett_master.exe`. Connect to the internet for first-time setup and check **System → Runtimes** for any missing components.
4. Choose a console profile in **Settings → Graphics** and a resolution in **Settings → Display**. Start with **Series S** if you're unsure.
5. Select **Prepare shaders**, then **Play**. The first run can take longer as the cache fills.

Press **F9** for frame times and **F10** for in-game settings. To change the PC keymap before playing, open **Settings → Controls → Key bindings**. When saving is available, **Pause → Game → Exit** returns you to the desktop.

## Install on Linux (experimental)

Choose `vicki-linux-x86_64.tar.gz` on the [releases page](https://github.com/lugS0/VIcki/releases) when available. Verify the checksum, extract into a new folder and run `./vicki-launcher` inside `vicki/`. The launcher runs natively on Linux. The same Windows runtime and shaders run through Proton or Wine.

Follow the [Linux guide](linux/README.md#desktop-quick-start) to set up the runner and shader compiler. Releases with only a Windows ZIP, including `v1.0.0-rc.1`, support the [terminal launch path](linux/README.md#terminal-quick-start-with-proton). Test gameplay on your hardware before adding [VIckiMOD on Linux](linux/README.md#vickimod-and-gameplay-checks).

## Add VIckiMOD

VIcki loads native plugins and exposes the game's resources to them. [VIckiMOD](https://github.com/lugS0/VIckiMOD) supplies the shared `vickimod_core.dll` and individual `.asi` plugins. For example, the vehicle plugin can ask VIcki to substitute a texture when the game reads it.

1. Start the game once without mods, then close it and back up your saves.
2. In launchers with **Mods → Install mod → Browse VIckiMOD**, choose the plugins you want, download the selected ZIPs and [review the installation](docs/modding.md#browse-vickimod-on-github). This requires a signed VIckiMOD release. For older launchers or manual setup, follow the [VIckiMOD instructions](https://github.com/lugS0/VIckiMOD#readme).
3. In the launcher, open **Mods**, enable **Native mods** and check the core and the plugins you want. Start the game again.

To update a managed installation, choose **Mods → Install mod → Check for updates**. Review the release notes, changed plugin ZIPs and download size before proceeding. The launcher keeps compatible generated data and leaves disabled plugins turned off.

Only install native code you trust. If a problem appears, turn off **Native mods** and restart to compare. See [how the projects work together](docs/modding.md) for the folder layout, optional plugins and logs.

## Update manually

**Switching from an earlier fork build?** Download the first VIcki archive manually. Older launchers look for the previous archive names. Follow the [migration steps](docs/installation.md#switch-to-vicki) to keep your settings and saves.

Select **Check for updates** in the version menu or **Settings → Launcher → Version**. This checks [VIcki releases](https://github.com/lugS0/VIcki/releases) for your platform only when you ask. Stable builds look for stable releases. Prerelease builds also look for release candidates.

Use **Open releases** to download the archive and checksum. Back up settings, saves and mod data. Extract the new build into a separate folder, check that the launcher uses the new `vicki.exe`, then try it before adding compatible mods. Keep the old folder until you have verified your saves.

## Guides

Reading this from a ZIP? [Open this section on GitHub](https://github.com/lugS0/VIcki#guides) to follow the links below.

| I want to… | Guide |
| --- | --- |
| Set up the launcher, choose folders or use the command line | [Installation](docs/installation.md) · [Configuration](docs/configuration.md) |
| Remap actions or set up a controller | [Controls](docs/controls.md) |
| Tune image quality, HDR or frame generation | [Graphics](docs/graphics.md) |
| Install, update or remove plugins | [Modding guide](docs/modding.md) |
| Build a native plugin | [VIcki Modding API](docs/modding-api.md) · [Host services](docs/mod-host.md) · [C/C++ header](docs/examples/vicki_mod_api.h) · [Rust SDK](crates/vicki-mod-api) · [Proposed extensions](docs/modding-api-proposals.md) |
| Investigate stutter, startup errors or crashes | [Performance](docs/performance.md) · [Troubleshooting](docs/troubleshooting.md) |

## Build from source

Use the `main` branch. Follow the [Windows build guide](docs/building.md) for prerequisites and checks. See [versioning](docs/versioning.md) for build identification and [local packaging](docs/packaging.md) for the separate mod-free share ZIP.

## Contributing

Maintainers coordinate development on `main`. Issues are disabled here and only collaborators can open pull requests. See the [PR guidelines](CONTRIBUTING.md#one-problem-per-pr) and [testing guide](docs/development/testing.md).

## License and credits

VIcki builds on **VODKA** by **skuza** and the work of the LarpCity and VIctory communities. The [replacement shaders](shaders/replace/README.md) are written by hand or adapted from the layer's own shader translation output.

VIcki is licensed under **GPL-3.0-or-later**. Third-party source retains its upstream notices. Publish each binary release alongside equivalent access to the complete corresponding source for that exact build at no additional charge, including its build scripts, shader sources, and launcher sources when applicable. See [LICENSE](LICENSE) and [GPLv3 section 6](https://www.gnu.org/licenses/gpl-3.0.html#section6).

<details>
<summary>Full upstream credits and acknowledgements</summary>

- **VIctory**, by Marvisak and contributors, provides the original Xbox Series compatibility layer. [VIctory](https://github.com/Marvisak/VIctory).
- **XCL**, by ivall and contributors, served as a reference for title behavior. The resulting fixes were written in VIctory's code. [XCL](https://github.com/ivall/xcl).
- **[@frizzynero](https://github.com/nerofrizzy)** (GitHub nerofrizzy) contributed the ideas and implementation behind the shader cache write fallback and opt-in sun-shadow tile packing adapted from [Whiskey v0.1.1](https://github.com/nerofrizzy/Whiskey/releases/tag/v0.1.1).
- **[oVolkra](https://github.com/skuza-oss/vodka/pull/991)** corrected the layout of 3D texture mip levels across depth blocks in VODKA and [LarpCity](https://github.com/larpcity/larp/pull/4123).
- **[wh0am-i](https://github.com/skuza-oss/vodka/pull/1314)** contributed the design for retaining warm pipeline lists across configurations.
- **[borxR](https://github.com/skuza-oss/vodka/pull/1324)** contributed save read size checks.
- **[YCX81](https://github.com/skuza-oss/vodka/pull/1327)** contributed launcher diagnostics for fatal missing imports.
- **[CreativeNa](https://github.com/skuza-oss/vodka/issues/1323)** reported a compiler compatibility problem in two replacement shaders.
- **[VGLALALA](https://github.com/VGLALALA/vodka-rdna/pull/63)** identified five pixel shaders for the optional Radeon discard workaround.
- **[joshdude/PengVIn](https://git.gtahub.st/joshdude/PengVIn)** (GPL-3.0-or-later) provided the basis for Linux PCIe and Resizable BAR diagnostics, log search that ignores ANSI escape sequences, and the sharded texture layout cache.
- **[larp-more-better](https://github.com/larp-more-better/larp-more-better)** (GPL-3.0-or-later) contributor **EmanuelErnesto** provided single-pass mip-0 detiling and direct plain-file DirectStorage reads (larp-more-better PR #219).
- **[geektechniquestudios](https://github.com/larpcity/larp/pull/2998)** developed the fog tile bounds fix, ported to VODKA by **[rinsrevenge](https://github.com/skuza-oss/vodka/pull/404)**.
- **Darner**, by TrustNo1 and contributors, provided mouse and keyboard bindings, 1:1 mouse look, map and menu hooks, and post-processing shader/hook strips (`depth_of_field`, `vignette`, `aim_vignette`, `dark_edges`, originally by way of VIda and ZiZc3's VI-Patch) ported from `v2026.12.04.01`. Darner also provided the benchmark baseline. [Darner](https://git.gtahub.st/TrustNo1/Darner).
- **larp (CNF build)** and its contributors provided the direct source base for upstream VODKA. [CNF-larp-GTA-6](https://github.com/roystonfernz21/CNF-larp-GTA-6).
- **Community Enhanced larp** (`gamingwithhomie/larp`) and its contributors provided several ported correctness, stability, performance, and screen-effect toggles (save recovery, indirect-record validation, BC7 dictionary decoding, GPU buffer sync/readback, `Wait32BitValueX` mask, Chapter 1 hang fix, upload deduplication, VRAM/RT/query optimizations, and PR #591 screen-effect wiring). [gamingwithhomie/larp](https://github.com/gamingwithhomie/larp).
- **VI-Ultrawide**, by outcome, provides ultrawide and any-resolution support with a scaled HUD (v0.1.9, built in as `crates/larp-ultrawide`). [outcome/VI-Ultrawide](https://github.com/outcome/VI-Ultrawide).
- **Universal MFG-Unlocker** (`dashdogy/MFG-Unlocker`), downloaded on demand with pinned SHA-256 verification by the launcher and `scripts/get-runtimes.ps1`, unlocks native Streamline DLSS Frame Generation on RTX 20/30/40 GPUs. [dashdogy/MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker).
- **OceanDrive**, by SpaYco and contributors (GPL-3.0), provided async depth-tested geometry / depth-only / shadow / quad-mask PSO compilation, slow PSO stall diagnostics, Series S native TAAU upscaler fallback, and automatic NVIDIA shader-heap profile setup. [OceanDrive](https://oceanport.site/SpaYco/OceanDrive).
- **Upstream `larpcity/larp`** contributors (GPL-3.0-or-later) provided dozens of ported CPU/GPU/DXR/shader/correctness improvements integrated across `v0.3.0`–`v0.4.0` (including `#930`, `#1017`, `#1092`, `#1127`, `#1140`, `#1400`, `#1403`, `#1418`, `#1432`, `#1436`, `#1437`, `#1444`, `#1447`, `#1459`, `#1465`, `#1477`, `#1526`, `#1549`, `#1585`, `#1640`, `#1679`, `#1684`, `#1700`, `#1712`, `#1713`, `#1716`, `#1717`, `#1719`, `#1735`, `#1755`, `#1769`, `#1774`, `#1818`, `#1820`, `#1837`, `#1860`, `#1864`, `#1874`, `#1965`, `#2458`, `#3096`, `#3121`, `#3145`, `#3251`, `#3531`). [larpcity/larp](https://github.com/larpcity/larp).
- **GIMZZY** (`GimzzyLarpSrcV3.0.0`, GPL-3.0-or-later) provided the audio crackling fix suite (MMCSS `"Pro Audio"` + `THREAD_PRIORITY_TIME_CRITICAL`, x86_64 MXCSR FTZ+DAZ denormal flushing, 60 ms XMA decoded-ahead lead buffer, pooled XMA/Opus buffers, non-blocking refill, 50 ms dry-hold), RAM/VRAM leak & settle-hitch cures (`drivercache` NVIDIA DXCache working-set trimmer, `sweepfree`, `cardwait`, placed-view shape ring & descriptor normalization), GPU overlap/RT improvements (`sendprep`, `placeline`, `cullfirst`, `LARP_RT_FAST_TRACE`), and `larp-shader` passes (`meshexact`, `interphigh`, `f16native`).
- **DropItLikeItsHot** (`RicerBoy/DropItLikeItsHot`, GPL-3.0-or-later), **MiniXS** (`Androtim/MiniXS`, GPL-3.0-or-later), and **Boxon** (`CaullenOmdahl/Boxon`, GPL-3.0-or-later) provided `LARP_FILLED_LEVELS` (`#764`), the `descriptor::remake` / `with_host_or_pending` fixes (`#469`/`#471`), 64-way address-striped `watch.rs` + 4 KiB dirty tracking + 2 MiB `cold_skip` + hybrid `frame.rs` spin-sleep + dynamic MMCSS `"Games"` worker boost (`MiniXS #482`).

</details>
