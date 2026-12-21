# How Six VODKA works with Six Mods

Six VODKA runs the game on its own. Its native loader can also load Windows x64 DLLs and ASI plugins. [Six Mods](https://github.com/lugS0/six-mods) provides a shared library, gameplay plugins, tools and configuration. The share package excludes mods in every profile.

```mermaid
flowchart TD
    Launcher[Six VODKA launcher] --> Runtime[Six VODKA runtime]
    Runtime --> Game[Game]
    Runtime --> Loader[Native mod loader]
    Loader --> Core[six_core.dll]
    Loader --> Plugins[Selected Six ASI plugins]
    Plugins -->|Use shared services| Core
    Plugins -->|Offer replacements| Providers[Six VODKA asset interfaces]
    Runtime -->|Check when loading assets| Providers
```

A plugin can use the shared Six services, the host's asset interfaces, or both. For example, `six_vehicles.asi` can provide replacement textures and vehicle names. The runtime checks the original asset and the proposed replacement when the game requests it. The original archives stay intact.

## Install a compatible set

1. Start the unmodified runtime first. Close the game and back up your saves. Only install native plugins you trust. They run code on your PC and can access files.
2. Check the game build and host requirements in the [Six Mods documentation](https://github.com/lugS0/six-mods#readme). Use the core, plugins and data from a compatible set. Some plugins need the provider interfaces in this fork.
3. Open **Mods → Open mods folder** in the launcher. Copy the contents of the package's `mods/` into that folder. Keep the plugins directly beside `six_core.dll`, with plugin data under `six_mods/`.
4. Leave optional plugins outside the active folder until you have checked their [individual requirements](https://github.com/lugS0/six-mods/blob/main/docs/07-optional-plugins.md). Some use separately prepared assets.
5. Refresh **Mods**, enable **Native mods** and check that the core and desired plugins are enabled. Changes apply at the next launch.

Here is an example after starting a session with the interiors and vehicles plugins. The selected plugins can vary by build.

```text
vodka-runtime/
├── vodka.exe
├── vodka-launcher.exe
├── shader-replace/
└── mods/
    ├── six_core.dll
    ├── six_interiors.asi
    ├── six_vehicles.asi
    └── six_mods/
        ├── catalog/
        ├── logs/
        └── saves/
```

If the launcher lists no plugins, check for an extra `mods/mods/` level. Keep settings and mod data backed up when changing plugins. Some gameplay changes can persist in saves.

## Diagnose loading

- **Check the host first.** Turn off **Native mods**, restart and repeat the same steps. For a command-line test, set `LARP_NO_MODS=1` before launching. Unset it to re-enable the launcher switch.
- **Check discovery.** The extra folder selected in the launcher or through `LARP_MODS_DIR` takes precedence. Duplicate names may be skipped. ViceHook can take over nearby ASIs. Six VODKA only discovers provider exports on modules it loads directly.
- **Check the logs.** Open **Logs** in the launcher for load failures. Look at `mods/six_mods/logs/six_core.log` for Six registration and game build checks. Enable one plugin at a time with its dependencies and restart.
- **Check actual use.** A provider can register successfully without matching an asset. For textures, look for `texture ranges active`. For streamed resources, look for `loose resource registered` and check the result in game.

**Native mods** and **VISE** are separate. Disabling native mods leaves VISE active. If VISE is installed, manage its loader, plugins and scripts in its own section. Luau scripts need `vise-luau.asi`. The launcher leaves conflicting files alone.

## Preview a mod package

Mod authors can [describe dependencies and preview an installation plan](mod-manifest.md) using the Six Vehicles example. The preview is read-only. Keep using the manual installation steps above to play.

## Write a native provider

Native loading builds on LarpCity. The provider interfaces are experimental and target Windows x64 and game build `1.0.2.1`. Restart after changing providers or assets.

| Goal | Read |
| --- | --- |
| Replace a fixed range of existing texture data | [Texture providers](texture-mods.md) and the [Rust example](examples/texture_provider.rs) |
| Supply an existing streamed resource, metadata or localized text | [Asset providers](asset-mods.md) |

Keep original files intact. Follow each interface's format, size and identity checks. For plugin configuration, gameplay controls and data preparation, use the [Six Mods repository](https://github.com/lugS0/six-mods).

[Back to Six VODKA](../README.md)
