# Install and update VIcki

Use this guide for Windows. On Linux, use the [native launcher with Proton or Wine](../linux/README.md#desktop-quick-start). The public Windows ZIP also includes the [Linux terminal scripts](../linux/README.md#terminal-quick-start-with-proton).

## Hardware and drivers

Use Windows 10 or 11 x64, an x86-64-v3 processor with AVX2 and a GPU with at least 8 GB of VRAM. NVIDIA RTX is the primary Windows target. AMD Radeon RX 6000 and newer cards are experimental.

Check for a Direct3D 12 driver with enhanced barriers, Shader Model 6.6, Resource Binding Tier 3 and 32-lane waves. Missing mesh shader support can cause objects to disappear. Hardware ray tracing needs DXR. See the [Direct3D capability requirements](https://microsoft.github.io/DirectX-Specs/d3d/HLSL_SM_6_6_DynamicResources.html#device-capability) and [Radeon notes](graphics.md#radeon).

## Choose a build

Start with [VIcki releases](https://github.com/lugS0/VIcki/releases). If the release you want has no Windows binaries, follow the [build guide](building.md). A GitHub source archive contains the project files and requires compilation.

| File, when available | Use |
| --- | --- |
| `vicki-win64.zip` | Public Windows build. Extract it and let the launcher download the recommended runtime components on first use. |
| `vicki-linux-x86_64.tar.gz` | Experimental Linux build with a native launcher. Install the runner separately and follow the shader compiler prompt in **System**. |
| `vicki-share-amd-nvidia.zip` | Local share package with a PC keymap, runtime components and command-line helpers. Extract it and open `vicki-runtime/`. |
| `VIcki-Setup.exe` | Per-user Windows installer. Choose a dedicated installation folder. |

When a checksum is supplied, compare it with the SHA-256 of the file you downloaded before opening it. Run this in PowerShell from your download folder, substituting the actual filename.

```powershell
Get-FileHash -Algorithm SHA256 .\vicki-win64.zip
```

## First launch

1. Extract the complete package into a fresh, writable folder outside the game folder. Keep the launcher, runtime and `shader-replace/` from the same build together.
2. For launcher settings that travel with the installation, create an empty `vicki-portable.txt` beside `vicki-launcher.exe` before opening it. [Data and cache locations](configuration.md#data-and-cache-locations) are separate settings.
3. Open `vicki-launcher.exe`. Choose your own game folder containing `game_scarlett_master.exe` and its accompanying files. Check **Settings → Launcher → Folders** if the launcher points to an older core or data directory.
4. Connect to the internet for first use. The launcher downloads missing recommended components, including the Direct3D 12 Agility SDK, SDL3 and the graphics components selected for your GPU and settings. Check **System → Runtimes** for **Verified**. If a download fails, reconnect and choose **Install recommended**. Select **Repair** for a failed verification. The launcher leaves verified files in place and skips optional local imports such as Frame Warp. To manage downloads yourself, disable **Install runtimes automatically** under **Settings → Launcher**.
5. In **Settings → Graphics**, choose **Console quality** and a separate **Quality preset**. Set resolution and frame rate in **Settings → Display**. Try **Series S** with frame generation off for the first session.
6. Select **Prepare shaders**, let it finish, then select **Play**. Check that the game opens before [installing mods](modding.md).

For missing WebView2, driver issues or a mismatched core, see [troubleshooting](troubleshooting.md).

## Switch to VIcki

Download the matching archive from [VIcki releases](https://github.com/lugS0/VIcki/releases). Older launchers look for different filenames. Extract the entire archive into a new folder and keep the old installation until you have checked your saves.

- Open `vicki-launcher.exe` on Windows or `./vicki-launcher` on Linux. Choose the bundled `vicki.exe` under **Settings → Launcher → Folders**. Check the data directory before playing. The launcher can find saves in earlier installations.
- Existing configuration directories and the old portable marker still work. For a new portable setup, use `vicki-portable.txt`. Update desktop shortcuts and any scripts that call the old executables.
- New installations use the **VIcki** theme. To switch an existing installation, choose **Settings → Launcher → Theme → VIcki**. **Ember** keeps the orange palette.
- If you launch with custom environment variables, update the [fork-specific flags](configuration.md#environment-variables-for-the-fork). Game data paths are separate from the mod installation.
- Start with an empty `mods/` folder. Install a matching VIckiMOD build and rebuild third-party plugins with the [VIcki API](modding-api.md). The host expects `vicki_*` exports and `vicki-mod.json` manifests. Mod settings and sidecars from earlier builds are incompatible.

## Change builds or roll back

In the version menu or **Settings → Launcher → Version**, select **Check for updates** to query the public releases of `lugS0/VIcki`. Opening the launcher or the menu makes no release request. The check looks for a Windows ZIP or Linux archive for your platform and a checksum file. Stable builds check stable versions. Prerelease builds also check release candidates. If no suitable archive exists, the launcher names the missing file.

Use **Open releases** to download and verify the archive yourself. Earlier builds such as `v1.0.0-rc.1` have only this button. Installing graphics components in **System → Runtimes** is independent of changing the launcher and core.

1. Close the game. Record your active data and cache directories and use **Saves** to back up progress. Close the launcher. Keep a copy of your keymap, settings, custom shaders and `mods/vickimod/` data.
2. Extract the desired build into a separate folder. Check **VIcki core** in **Settings → Launcher → Folders** before you start. Use the bundled shaders. An override can still point to the old installation.
3. Confirm the expected save directory is selected. Two installations can share data, so keep the backup even when testing in another folder.
4. Start the game without mods. Restore compatible plugins and their data after the base build works. Keep the previous installation until you confirm the change.

To roll back, reopen the previous launcher and check its core and data paths. Older builds may ignore newer settings. See [cache reuse](performance.md#shader-preparation) before clearing a cache.

[Back to VIcki](../README.md)
