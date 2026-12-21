# Troubleshooting

Start with a clean launch. Keep your current installation and saves intact. Change one setting at a time and retry the same action.

| Symptom | What to check |
| --- | --- |
| The launcher reports a missing WebView2 runtime | Install or repair the Microsoft Edge WebView2 Evergreen Runtime. The [command line](configuration.md#direct-powershell-launch) works without WebView2. |
| The launcher cannot find the game | In **Settings → Launcher → Folders**, choose the folder containing `game_scarlett_master.exe` and the associated game files. |
| The core and launcher builds differ | Select **Use bundled vodka.exe** if offered, or **Locate core** and choose the `vodka.exe` beside `vodka-launcher.exe`. Check the shader replacement path for an override. If files are missing, extract the complete archive again into a fresh folder. |
| Shader preparation stalls or fails | Check **Logs**, disk space, available memory and the active cache path. See [shader preparation](performance.md#shader-preparation). |
| A runtime is missing or fails verification | Check **System → Runtimes** and use **Repair** where available. [Frame Warp](frame-warp.md) requires a local import. |
| Progress or settings appear to be missing | Check the active data directory before creating or importing a save. Compare the launcher path with [command-line paths](configuration.md#data-and-cache-locations). |
| A controller is missing or a button fires twice | Check the input mode and any remapping software. See [controller setup](controls.md#dualsense-and-other-controllers). |
| A mod fails to load | Disable native mods, retry and follow the [mod loading checks](modding.md#diagnose-loading). |
| Long frames or uneven camera motion | Use **F9** and compare the [hitch reports](performance.md#diagnosing-long-frames) for the same scene. |
| Radeon startup failures or missing textures | Start with frame generation and FSR off. Review [Radeon limitations](graphics.md#radeon). |

## System checks

Open **System → Health → PC recommendations** to check the page file, GPU selection, driver, NVIDIA shader cache profile, hardware-accelerated GPU scheduling, game files, controller remappers, overlays, RAM, disk space and VRAM settings. **Apply all recommended** applies eligible fixes together. Page file and GPU scheduling changes require administrator approval and a restart.

## Repeated GPU crashes

For a repeatable GPU crash, enable **Settings → Advanced → GPU crash diagnostics** before launching again. This adds diagnostic overhead. Turn it off after collecting the log. Command-line users can set `LARP_D3D12_DRED=hw` for hardware breadcrumbs on supported devices.

## Collect a useful report

Record the build ID from `BUILD.txt` if present, the game build, GPU and driver, console profile, graphics settings and the shortest steps that reproduce the problem. Include whether it happens with native mods off. Review any copied diagnostics for personal paths and identifying details before sharing. Keep game files, saves, caches and raw dumps private.

[Back to Six VODKA](../README.md)
