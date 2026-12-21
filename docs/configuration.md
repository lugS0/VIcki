# Configure the launcher and command line

## Data and cache locations

In **Settings → Launcher → Folders**, check the game folder, the core executable, the data directory for saves and settings, and the shader cache directory. Create `vodka-portable.txt` next to the launcher before first use to keep its own preferences there. This marker leaves existing saves and caches in place.

Run `.\vodka.exe config` to see the active data and cache paths. On Windows they default to `%LOCALAPPDATA%\larp\data` and `%LOCALAPPDATA%\larp\cache`. If a `data` or `cache` folder already exists beside `vodka.exe`, as in a portable installation, that folder is used instead, and the launcher picks it up on first run too. Set `LARP_DATA_DIR` and `LARP_CACHE_DIR` to use other locations outside the source checkout.

The share package already includes a `data/` folder with the PC input preset. Its command-line helpers select `data/` and `cache/` under the runtime folder. If the launcher and a command-line session show different saves, compare their paths first.

## Launcher preferences

New installations follow the Windows display language. Choose **Settings → Launcher → Language** to switch languages or return to **System Default**. This setting only changes the launcher. The game has its own text and subtitle setting.

To watch the opening videos, turn off **Settings → Game → Skip intro videos** before starting the game.

To import LarpCity saves, open **Saves**. The launcher backs up your current VODKA saves before importing.

## In-game settings

- **F9** cycles through the compact overlay, the full overlay and off. Both show the running VODKA version, FPS and frame time. The full view plots the last 120 frames and marks hitches with a dot and their duration.
- **F10** opens **Graphics**, **Display**, **Controls**, **Key bindings** and **Advanced**. Click a tab, scroll the list and drag sliders, or use Tab and the arrow keys. On a controller, use the shoulder buttons and D-pad. The info panel shows when each change takes effect. Set the resolution in the launcher before starting the game.
- To restore one setting, choose **Reset to default**, press Delete or use X on a controller. An orange dot marks a saved value that differs from the default.

Find these settings under **F10 → Display → Overlays**. The launcher also offers performance overlay size and alerts.

- **Performance overlay size** scales F9 from 75% to 200% (default 100%). Enable **Performance overlay** in the launcher to see the size control there. The panel shrinks to fit. `LARP_PANEL_SCALE` overrides the saved size.
- **Performance overlay position** moves F9 to any corner. The default is top left. Set `LARP_PANEL_POSITION` to `top-left`, `top-right`, `bottom-left` or `bottom-right` to override `panel_position`.
- **Settings menu size** scales F10 from 75% to 115% (default 100%). `LARP_MENU_SCALE` overrides `menu_scale`.
- **Overlay opacity** sets the background of F9, F10 and notices from 40% to 100% (default 80%). `LARP_OVERLAY_OPACITY` overrides `overlay_opacity`. Both percentage overrides accept `85`, `85%` or `0.85`. F10 saves these choices in `settings.ini`.
- Open **F10 → Display → Performance alerts** to change the default **Auto** mode. Press **F11** during a warning to dismiss alerts until you restart the game. **Always** shows what limits FPS at the top of the screen. In this mode, **F11** hides or shows the bar. Choose **Off** to stop alerts.

## First-person camera

On game version 1.0.2.1, turn on **First-person view** under **F10 → Display → Camera** or **Settings → Game → Camera** in the launcher. **F7** switches views. **First-person field of view** sets the horizontal angle at 16:9 from 70° to 120°. Zoom and camera effects can change the visible angle. Use **Reset to default** in F10 to restore the original angle.

## Photo mode export

Use the game's capture action in photo mode to save a full-size SDR PNG. The file is in the `screenshots` folder under Six VODKA's active data directory. Run `vodka.exe config` to see the directory, or set `LARP_DATA_DIR` to choose it. HDR10 captures are converted to SDR for the PNG.

## Portable command-line helpers

Run `configure.cmd` once from the extracted Six share package and enter the game folder when prompted. It writes `game-dir.txt` beside the runtime. Keep that file local. A first run may prompt for permission to configure the NVIDIA driver profile.

| Helper | What it runs |
| --- | --- |
| `prepare-shaders.cmd` | Shader preparation without starting a game session |
| `play-series-s.cmd` or `play-series-s-no-rt.cmd` | Series S profile, with the second script disabling ray tracing |
| `play-vodka.cmd` or `play-no-rt.cmd` | Series X profile, with the second script disabling ray tracing |

## Direct PowerShell launch

Open PowerShell beside `vodka.exe`. The following example requests Direct3D, DLSS, Streamline, MFG-Unlocker, FidelityFX and SDL3. Use `-Components D3D12` for Direct3D alone. The downloader verifies pinned hashes. Review the license terms for the components you install.

```powershell
.\scripts\get-runtimes.ps1 -Components D3D12,DLSS,Streamline,MFG,FSR,SDL3
$env:LARP_DLSS_PATH = Join-Path $PWD.Path 'dlss'
$env:LARP_STREAMLINE_DIR = Join-Path $PWD.Path 'streamline'
$env:LARP_MFG_UNLOCKER = Join-Path $PWD.Path 'mfg\MFGUnlocker.dll'
$env:LARP_FSR_PATH = Join-Path $PWD.Path 'fsr'
$env:LARP_RESOLUTION = '1920x1080'
$env:LARP_FRAME_RATE = '60'
$gameDir = Read-Host 'Folder containing the game executable'
.\vodka.exe run (Join-Path $gameDir 'game_scarlett_master.exe') --execute --console series-s
```

The environment overrides above apply to processes started from that PowerShell session. Close the session to discard them. See [graphics](graphics.md) for upscaling options and [performance](performance.md) for shader preparation.

[Back to Six VODKA](../README.md)
