# How VIcki works with VIckiMOD

VIcki runs the game on its own. Its native loader can also load Windows x64 DLLs and ASI plugins. [VIckiMOD](https://github.com/lugS0/VIckiMOD) provides a shared library, gameplay plugins, tools and configuration. The share package excludes mods in every profile.

```mermaid
flowchart TD
    Launcher[VIcki launcher] --> Runtime[VIcki runtime]
    Runtime --> Game[Game]
    Runtime --> Loader[Native mod loader]
    Loader --> Core[vickimod_core.dll]
    Loader --> Plugins[Selected VIckiMOD ASI plugins]
    Plugins -->|Use shared services| Core
    Plugins -->|Offer replacements| Providers[VIcki asset interfaces]
    Runtime -->|Check when loading assets| Providers
```

A plugin can use the shared VIckiMOD Core services, the host's asset interfaces, or both. For example, `vickimod_vehicles.asi` can provide replacement textures and vehicle names. The runtime checks the original asset and the proposed replacement when the game requests it. The original archives stay intact.

Writing a plugin? Start with the [VIcki Modding API](modding-api.md) for a first provider you can test without the game. The [host guide](mod-host.md) covers logging, settings and startup events with C, C++ and Rust examples.

## Install a compatible set

1. Start the unmodified runtime first. Close the game and back up your saves. Only install native plugins you trust. They run code on your PC and can access files.
2. Check the game build and host requirements in the [VIckiMOD documentation](https://github.com/lugS0/VIckiMOD#readme). Use the core, plugins and data from a compatible set. Some plugins need the provider interfaces in this fork.
3. Open **Mods → Open mods folder** in the launcher. Copy the contents of the package's `mods/` into that folder. Keep the plugins directly beside `vickimod_core.dll`, with plugin data under `vickimod/`.
4. Leave optional plugins outside the active folder until you have checked their [individual requirements](https://github.com/lugS0/VIckiMOD/blob/main/docs/07-optional-plugins.md). Some use separately prepared assets.
5. Refresh **Mods**, enable **Native mods** and check that the core and desired plugins are enabled. Changes apply at the next launch.

Here is an example after starting a session with the interiors and vehicles plugins. The selected plugins can vary by build.

```text
vicki-runtime/
├── vicki.exe
├── vicki-launcher.exe
├── shader-replace/
└── mods/
    ├── vickimod_core.dll
    ├── vickimod_interiors.asi
    ├── vickimod_vehicles.asi
    └── vickimod/
        ├── catalog/
        ├── logs/
        └── saves/
```

If the launcher lists no plugins, check for an extra `mods/mods/` level. Keep settings and mod data backed up when changing plugins. Some gameplay changes can persist in saves.

## Diagnose loading

- **Check the host first.** Turn off **Native mods**, restart and repeat the same steps. For a command-line test, set `LARP_NO_MODS=1` before launching. Unset it to re-enable the launcher switch.
- **Check discovery.** The extra folder selected in the launcher or through `LARP_MODS_DIR` takes precedence. Duplicate names may be skipped. ViceHook can take over nearby ASIs. VIcki only discovers provider exports on modules it loads directly.
- **Check the logs.** Open **Logs** in the launcher for load failures. Look at `mods/vickimod/logs/vickimod_core.log` for VIckiMOD Core registration and game build checks. Enable one plugin at a time with its dependencies and restart.
- **Check actual use.** A provider can register successfully without matching an asset. For textures, look for `texture ranges active`. For streamed resources, look for `loose resource registered` and check the result in game.

**Native mods** and **VISE** are separate. Disabling native mods leaves VISE active. If VISE is installed, manage its loader, plugins and scripts in its own section. Luau scripts need `vise-luau.asi`. The launcher leaves conflicting files alone.

## Review a mod package and get its dependencies

Open **Mods → Install mod** to browse VIckiMOD or review a local package. You can review any supported manifest and cache its dependencies. A [signed VIckiMOD index](mod-manifest.md#approved-vickimod-installations) supports Core and all nine plugins. The combined ZIP still supports Core, Vehicles and Interiors.

### Browse VIckiMOD on GitHub

1. Stop the game and save the runtime folder in Settings. In **Mods → Install mod**, choose **Browse VIckiMOD** for a new installation or **Check for updates** for an active managed installation. The launcher checks [lugS0/VIckiMOD releases](https://github.com/lugS0/VIckiMOD/releases) only when you ask. This step retrieves release details, two JSON files and their signatures.
2. Check the displayed version and publisher. Select the plugins you want. Each selected plugin shows its ZIP name and size. Core is included once. **New downloads** counts only the ZIPs missing from the verified cache.
3. Choose **Download and verify**. You can cancel and retry. Completed ZIPs stay cached. The launcher skips this step if every selected ZIP is already verified.
4. Review external inputs separately. For example, Real Car Logos requires its own download approval or a local file. Choose **Review installation** to check destinations and approve native code and any required preparation tools.

Stable launchers consider stable releases. Prerelease launchers also consider release candidates. If there is no compatible published release, you can still use local files. The browser declines older versions than the installed managed set. Use the local workflow if you intentionally need to roll back.

Search by plugin name, ID or feature. For example, searching for **Real Car Logos** finds Vehicles. With an active installation, filter by **Installed** or **Available to add**. **ZIP changed** appears when a comparison finds changes. Filtering leaves the selection intact. The review lists selected components, including required Core and any hidden by the filter, and counts cached ZIPs and ZIPs to download. **Clear search** restores the full list.

VIckiMOD uses one version for the whole set. The launcher shows the installed and available versions, flags a different build of the same version and displays GitHub release notes when available. A new release keeps your installed selections together. You can add plugins during the update. Settings and disabled plugins stay as they are. Compatible, intact catalogs and vehicle imports can be reused.

**ZIP unchanged** means the archive checksum matches the installed release. **Cached** means a verified copy is available locally. A missing or damaged ZIP can still require a download. Older installations may lack the information needed to compare ZIPs. Check **New downloads** for the actual transfer size. If the installation changes during review, run **Check for updates** again.

### Install individual VIckiMOD plugins

Use this offline workflow if you already have the release files.

1. From a single signed VIckiMOD release, put `vickimod-index.json`, `vickimod-index.json.sig`, `vicki-mod.json` and `vicki-mod.json.sig` together in a new folder.
2. Add `vickimod-core-win64.zip` and the ZIP for each plugin you want. For example, add `vickimod-gps-win64.zip` and `vickimod-story-win64.zip` for GPS and Story. Keep the original names and leave the archives intact. The launcher reads them locally.
3. Stop the game. Choose **vickimod-index.json** in the first file picker and **vicki-mod.json** in the second. Verify the publisher and release version, then select your plugins. Core is included automatically. See the sections below for the Interiors catalog and optional vehicle assets.
4. Choose **Review installation**, check the destinations and approve the native files and any required preparation tools. The launcher installs the selection together. Setup scripts and the standalone co-op server stay in their ZIPs.

To add another plugin from the identical signed index, keep Core and the new plugin ZIP in the folder. Select the new plugin. The launcher checks previously installed plugins and keeps them in place, including disabled plugins. You only need their ZIPs again for a repair or a different release. Unchecking an installed plugin here leaves it installed. **Uninstall** applies to the whole managed set.

### Review a combined package and optional inputs

1. Choose the mod ZIP and its matching `vicki-mod.json` file. A checksum match means the ZIP matches the description. Check that you trust the publisher before proceeding.
2. Select components and optional features. The launcher includes required components automatically. Selecting **VIckiMOD Vehicles** alone needs no external files. Select **Real Car Logos** to include the ZIP specified by the package. Optionally choose **VEHICLES.md** to add the display names.
3. Check each source, size and SHA-256. Use **Choose file** beside a dependency if you already have it or prefer to work offline. Keep ZIPs intact. **New downloads** excludes cached and locally selected files. Allow space for **Estimated output** plus temporary copies of the inputs.
4. Choose **Download and verify** or **Verify files**. You can cancel an active transfer. A failed file stays out of the cache. Completed inputs remain available. **Retry** reviews the package and checks the cache again before you approve another transfer.

If the package has no manifest, use the mod author's manual instructions. If a digest check fails, confirm the ZIP, manifest and dependencies came from the same supported release. Never edit a digest to make a mismatched file pass.

See the [manifest guide and VIckiMOD Vehicles example](mod-manifest.md) for the supported sources, cache location and command-line preview.

## Install VIckiMOD Interiors from the launcher

Stop the game and save your runtime folder in Settings. Select the ZIP and its matching manifest in **Mods → Install mod**. Leave any signature file beside the manifest. Choose **VIckiMOD Interiors**. VIckiMOD Core is included automatically. Older manifests that list only Core and Vehicles still work for those components.

Choose how to provide the required catalog.

- **Reuse interiors_catalog.json** if you have a trusted catalog from an earlier installation. Look under `mods/vickimod/catalog/generated/`. The launcher checks its structure, placement IDs and game build, then shows the path, SHA-256 and placement count. Reuse skips scanning and preserves your edits.
- **Generate from game files** if you need a new catalog. Save the correct game folder first. The native VIckiMOD Catalog tool in the ZIP reads `common.rpf` and `levels.rpf` locally. The launcher selects `vickimod-catalog.exe` on Windows x64 or `vickimod-catalog` on Linux x64. Both work offline without Python or extra downloads.

Choose **Review installation**. Confirm the destinations and native plugins. Check the generator name and SHA-256 before granting it permission to run under your user account. The scan uses four worker threads. The launcher shows elapsed time and stops the scanner after 90 minutes. You can cancel before installation. Only the validated catalog goes into `mods/vickimod/catalog/generated/`. Keep it private.

You can select VIckiMOD Vehicles in the same installation. Its optional asset importer has a separate permission. If either preparation fails, neither plugin is added. Existing files that differ are left in place. Use a fresh installation to keep a separate set of generated data.

## Install VIckiMOD Vehicles from the launcher

1. Stop the game. Save the correct runtime and game folders in launcher settings. For a signed package, leave the matching `vicki-mod.json.sig` next to `vicki-mod.json`. Select the ZIP and JSON as described above. If you only need the plugin, leave **Real Car Logos** unchecked.
2. Once any selected inputs are verified, choose **Review installation**. Check the publisher or reviewed build, runtime path, and destination list. The launcher uses the runtime's default `mods/` folder. A directory ending in `/` counts as one destination.
3. Approve the native files only if you trust them. For an import, check the selected executable and its SHA-256 before granting separate permission. The launcher uses `tools/vickimod-logos.exe` on Windows x64 and `tools/vickimod-logos` on Linux x64. It uses the original game files and verified local inputs to prepare about 3.1 GiB of assets. Like other native programs, the tool runs with your user permissions.
4. Choose **Install**. You can cancel during preparation or validation. On success, check the refreshed **Mods** list. The launcher leaves **Native mods** and your existing settings unchanged. New plugins can load the next time you play if native loading is enabled.

Moving from Real Car Logos 1.7 to 1.9 requires a new import. Choose a signed VIckiMOD release that requests [the original 1.9 ZIP](https://github.com/robin00795/gta6-real-car-logos/releases/tag/v1.9). Keep the names option selected if you used it before. The launcher can reuse the identical names list. It replaces the managed vehicle data and leaves your settings and streaming cache in place. Older packages still use 1.7.

On first install, the launcher can reuse identical files but leaves ownership with you. It stops on conflicting files, disabled copies outside its record, a plugin in an extra folder that would override the selection, or an unmanaged vehicle import. Back up manual installations and use a fresh runtime if needed.

## Update, repair or uninstall VIckiMOD

Stop the game and open **Mods → Install mod**. The launcher reads `vickimod-install.json` beside `vicki.exe` and checks the files against their saved hashes. Checking a full vehicle import reads about 3.1 GiB. Keep the record alongside your mods when updating the runtime. It contains file hashes and versions. It never contains your settings, credentials or save data.

| Goal | What to do |
| --- | --- |
| Update VIckiMOD | Choose the new index or compatible ZIP and matching manifest. For a different release, supply every installed component and keep installed options selected. Review replacements and approve the native files. A plugin disabled in **Mods** stays disabled. |
| Repair missing files | Select the same package. Check the list of files to restore. Back up any modified files and move them aside first. |
| Reuse generated data | Look for **Reuse verified files**. Intact compatible assets skip the tool, game scan and downloads. A changed data version, format, game build or input hash requires a fresh import. |
| Remove individual plugins | Choose **Remove selected plugins**, select one or more names and check the review before confirming. VIckiMOD Core stays installed even if you select every plugin. Disabled copies are included. |
| Keep or delete generated data | Leave the box unchecked to reuse compatible files later. Selecting it affects only the plugins named beside it. Changing the selection resets this choice. After removal, use **Remove generated files for …** to clean up retained data without removing the remaining plugins. |
| Uninstall the whole set | Choose **Uninstall**, review the package and confirm removal. You do not need the ZIP. Leave **Remove generated files** unchecked to keep those files. |

For example, to remove Interiors and keep GPS, select only **VIckiMOD Interiors**. Leave the catalog in place to avoid a future scan. If another copy of the same plugin is present in the default or extra mods folder, the launcher protects its generated data. Manually installed or modified plugins may still load after managed removal. Check **Mods** and turn them off separately if needed.

The launcher keeps player settings, saves, logs, streaming caches, verified downloads, pre-existing files and local edits. It leaves shared Core files in place if another VIckiMOD plugin still needs them. A reinstall with retained vehicle data requires the matching **Real Car Logos** options. On Linux you can reuse verified assets from a managed Windows installation. For fresh imports and repairs on Linux, use a package and manifest with both importers. Older Windows-only packages can still install the plugin alone or reuse verified assets on Linux. Both platforms can regenerate the Interiors catalog.

## Write a native provider

Native loading builds on LarpCity. The [VIcki Modding API](modding-api.md) documents the experimental interfaces for Windows x64 and game build `1.0.2.1`. Restart after changing providers or assets.

| Goal | Read |
| --- | --- |
| Replace a fixed range of existing texture data | [Texture providers](texture-mods.md) and the [Rust example](examples/texture_provider.rs) |
| Supply an existing streamed resource, metadata or localized text | [Asset providers](asset-mods.md) |

Keep original files intact. Follow each interface's format, size and identity checks. For plugin configuration, gameplay controls and data preparation, use the [VIckiMOD repository](https://github.com/lugS0/VIckiMOD).

[Back to VIcki](../README.md)
