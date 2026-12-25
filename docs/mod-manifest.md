# Mod installation plans

**Schema 1.** A `vicki-mod.json` file describes one ZIP, its components and optional data preparation. The launcher can [review a package and cache dependencies](modding.md#review-a-mod-package-and-get-its-dependencies) without a game installation. A signed VIckiMOD index adds [individual plugin installations](modding.md#install-individual-vickimod-plugins). The command-line preview remains read-only.

## Preview individual VIckiMOD downloads

Use the signed `vickimod-index.json` and `vickimod-index.json.sig` from the same VIckiMOD release. Supply the **VIckiMOD version** from the release tag without its leading `v`. For example, for version 0.1.0 run these commands from the repository root with the [launcher build prerequisites](../README.md#build-from-source).

```powershell
$index = 'downloads/vickimod-index.json'
cargo run --locked --manifest-path launcher/src-tauri/Cargo.toml --example mod_plan -- --index $index "$index.sig" 0.1.0
cargo run --locked --manifest-path launcher/src-tauri/Cargo.toml --example mod_plan -- --index $index "$index.sig" 0.1.0 gps vehicles
```

The first command lists the verified catalog. The second returns Core, GPS and Vehicles in installation order. Each entry in `downloads` includes the release filename, dependencies, compressed bytes and SHA-256. The `downloadBytes` total counts Core once and covers only the selected ZIPs and their prerequisites. It excludes the compatibility bundle, external inputs such as Real Car Logos, and disk space for generated data.

Schema 1 supports `core`, `activities`, `coop`, `districts`, `gps`, `interiors`, `properties`, `robberies`, `story` and `vehicles`. Every plugin requires Core. Use each ID at most once. Feature selectors belong to the separate installation manifest below.

The launcher commands `inspect_mod_index` and `plan_mod_downloads` each verify the original UTF-8 bytes with the pinned publisher key in the SSH namespace `vickimod-index-v1`. They check the expected release version, game build, source commit format and full package list. Edited JSON, unsigned previews and signatures for `vicki-mod.json` fail verification. A preview reads only the index and signature. It cannot download, verify ZIP contents, install files or authorize helper tools.

## Browse and cache a release

`discover_vickimod` checks the first 100 public releases of `lugS0/VIckiMOD` on request. It compares versions numerically, excludes drafts, betas and combined-only releases, and allows RCs on prerelease launchers. A malformed newest candidate stops discovery. The launcher verifies both signed documents, the selected tag and the inventory before showing the catalog.

For an active managed installation, discovery compares the installed version and package digest with the signed index and its combined ZIP digest. A matching version with a different build is labeled separately. The installation preview must still match the receipt digest and version used for review. GitHub release notes are unsigned and shown as plain text only.

Split receipts record the SHA-256 of each installed ZIP in `packagePins`. Older receipts remain readable. When available, the launcher can recover missing pins from the previous signed index. Otherwise the comparison is unknown. These pins only inform the display. To reuse a ZIP, the launcher verifies a separate copy from the prior cache against the **new** signed length and SHA-256. Missing or corrupt sources remain on the download plan.

`plan_vickimod_packages` accepts the signed index digest and selectors. It resolves prerequisites and verifies the length and SHA-256 of cached ZIPs. `download_vickimod_packages` repeats this check and requires the exact missing digests approved by the player. The launcher constructs the URLs using the repository, release version and canonical filenames. The webview cannot choose a download URL or destination. Only the existing GitHub release CDN redirect is permitted.

Each verified archive is published to `vickimod-mod-packages-v1/<index-sha256>/` in the application cache. A canceled transfer can leave previously verified ZIPs available. Retry recalculates the selection and asks for approval again before any further download. To reclaim disk space, close the launcher and remove this cache folder. Installed plugins, generated data and the separate external input cache are unaffected. See [the player workflow](modding.md#browse-vickimod-on-github).

The first optional check below contacts GitHub and verifies any available release metadata without fetching plugin ZIPs. The second uses the same signed local fixture as [the split installation test](#test-a-local-split-release) and exercises cache hits, cancellation and selective repair without network access.

```sh
cargo test --locked --manifest-path launcher/src-tauri/Cargo.toml public_vickimod_discovery -- --ignored --nocapture
cargo test --locked --manifest-path launcher/src-tauri/Cargo.toml offline_release_downloads -- --ignored --nocapture
```

To rehearse an upgrade, set `VICKI_TEST_SPLIT_RELEASE` to a complete signed release and `VICKI_TEST_SPLIT_UPDATE` to a newer signed release with a mix of changed and unchanged ZIPs and compatible catalog data. Run the following check in an isolated test environment.

```sh
cargo test --locked --manifest-path launcher/src-tauri/Cargo.toml --bin larp-launcher -- --ignored offline_release_update local_split_release --nocapture
```

## Try VIckiMOD Vehicles

Run from the repository root with the [launcher build prerequisites](../README.md#build-from-source). The [VIckiMOD Vehicles example](examples/vickimod-vehicles/vicki-mod.json) describes the shared core and one plugin from a VIckiMOD Windows x64 package. The other plugins in the archive remain unselected. The example pins one specific build. A freshly rebuilt ZIP or tool can have a different checksum.

```powershell
$manifest = 'docs/examples/vickimod-vehicles/vicki-mod.json'
cargo run --locked --manifest-path launcher/src-tauri/Cargo.toml --example mod_plan -- $manifest
cargo run --locked --manifest-path launcher/src-tauri/Cargo.toml --example mod_plan -- $manifest vehicles
cargo run --locked --manifest-path launcher/src-tauri/Cargo.toml --example mod_plan -- $manifest vehicles/real-car-logos/names
```

Omit selectors to print the validated catalog. Supply one or more selectors to get a JSON plan. Add `--package PATH_TO_ZIP` immediately after the manifest path to check a local archive. The example reads only the files explicitly passed on the command line. Omit this flag to explore the example without the matching ZIP. Use `--offline` with Cargo if the build dependencies are cached.

| Selection | Components in order | External input bytes | Preparation |
| --- | --- | ---: | --- |
| `core` | Core | 0 | None |
| `vehicles` | Core, Vehicles | 0 | No asset changes requested |
| `vehicles/real-car-logos` | Core, Vehicles | 318,848,170 | Import original v1.7 ZIP and preserve credits |
| `vehicles/real-car-logos/names` | Core, Vehicles | 318,855,680 | Also pass the model list and require `vehicle-assets/models.json` |

These byte counts apply to the pinned 1.7 example. Signed combined packages can request Real Car Logos 1.9 instead. That ZIP is 328,522,826 bytes, or 328,530,336 bytes with the names list.

This older example and the [previous combined recipe](examples/vickimod/vicki-mod-windows-logos.json) have only a Windows importer. Linux can install the plugin alone or reuse a complete, compatible managed import. Use the current combined recipe below to prepare or repair assets on Linux. The `platform` field describes where a preparation tool runs. A valid plan cannot establish in-game compatibility.

## Try VIckiMOD Interiors

The [combined VIckiMOD manifest](examples/vickimod/vicki-mod.json) includes both native vehicle importers and the required Interiors catalog. The following commands preview a scan, reuse of a user-selected file, and a combined installation. They never open the game or the catalog.

~~~powershell
$manifest = 'docs/examples/vickimod/vicki-mod.json'
cargo run --locked --manifest-path launcher/src-tauri/Cargo.toml --example mod_plan -- $manifest interiors
cargo run --locked --manifest-path launcher/src-tauri/Cargo.toml --example mod_plan -- $manifest interiors/catalog/existing
cargo run --locked --manifest-path launcher/src-tauri/Cargo.toml --example mod_plan -- $manifest interiors vehicles/real-car-logos/names
~~~

Generation uses a native Rust tool bundled in the VIckiMOD ZIP. The launcher checks both executables against the approved manifest, stages the one for the current platform, then rechecks its digest before starting it with `generate --game-dir <folder> --jobs 4 --out <temporary-file>`. Four threads run in one process so cancellation stops the full scan. Interiors requires no external downloads.

## Write a manifest

Keep the manifest beside the completed ZIP so it can include the archive's SHA-256. Generate the package and helper digests from the actual build. Do not include credentials, local paths, saves, game data or imported files. Here is a complete minimal example with a placeholder digest.

```json
{
  "schema": 1,
  "id": "sample",
  "version": "1.0.0",
  "gameBuild": "1.0.2.1",
  "package": {
    "file": "sample.zip",
    "sha256": "0000000000000000000000000000000000000000000000000000000000000000"
  },
  "components": [
    {
      "id": "sample",
      "name": "Sample plugin",
      "install": [
        { "from": "optional/sample.asi", "to": "mods/sample.asi" }
      ]
    }
  ]
}
```

### Package and components

- Use UTF-8 JSON up to 256 KiB. Use named objects, unique keys and only the fields listed here. Digests are 64 lowercase hexadecimal characters. IDs match `[a-z][a-z0-9-]{0,63}` and are unique within their parent. Display names and dependency version labels are nonempty, without control characters, up to 128 bytes.
- `schema` is the integer `1`. The root `id` and SemVer `version` describe the mod package. `gameBuild` has four decimal parts. Planning compares it to the supported game build in [version.toml](../version.toml). No game files are inspected. `package.file` is a ZIP basename and `package.sha256` covers the entire archive.
- `components` contains 1–64 entries. Each has `id`, `name` and a nonempty `install` list of exact file mappings. `from` names a ZIP entry and `to` names its destination under `mods/`. Wildcards and whole-archive extraction are unsupported.
- Optional `requires` lists component IDs within the package. The planner validates the whole graph, including unselected components. It rejects duplicates, missing dependencies and cycles. It emits each prerequisite once, picking the first available component in manifest order.
- Optional `features` lists preparation choices for a component. A feature or input defaults to required when its parent is selected. Set `optional` to `true` to make it opt-in.

### Features and inputs

A feature has `id`, `name`, `dataVersion` (SemVer), `dataFormat` (positive integer), `estimatedOutputBytes`, `inputs`, `prepare` and `install`. Version generated data independently of the plugin. For example, replacing the plugin can leave the vehicle data version and format unchanged. The estimate covers generated data only. Budget separately for the package, temporary files, backups and runtime caches.

Each input needs `id`, `version`, `url`, `bytes` and `sha256`. Pin an exact file. Use canonical HTTPS URLs up to 2,048 bytes with a DNS hostname and a file path. Omit credentials, port and fragment. Duplicate URLs must agree on the digest. Duplicate digests must agree on byte count. All sizes are positive integer bytes. The sum of declared sizes and estimates must fit in a JavaScript safe integer.

An input can add `requiredOutputs` to its feature's checks. For example, the optional names list adds `vehicle-assets/models.json` only when selected. Every input must be used by a preparation step.

### Preparation and outputs

`prepare` is an ordered list of typed requests. The planner accepts three forms.

| Step | Fields and behavior |
| --- | --- |
| `package-tool` | Optional first step. `path` identifies a tool inside `tools/` in the package. Pin its `sha256`. Use `platform` of `windows-x86_64` with an `.exe` or `linux-x86_64` with an extensionless binary. A Windows tool can also supply `linuxPath` and `linuxSha256` together for an extensionless Linux executable. Both builds share up to 64 typed `args`. |
| `copy-zip-member` | Name a required `input`, a single relative ZIP `member` and a unique `to` file listed in the feature's outputs. Without a tool, copies must account for all outputs and cannot generate directories. |
| `interior-catalog` | Sole step of the required catalog feature. Pin `tools/vickimod-catalog.exe` with `path` and `sha256` and `tools/vickimod-catalog` with `linuxPath` and `linuxSha256`. The feature has no input downloads. Its only installed output is `mods/vickimod/catalog/generated/interiors_catalog.json`. |

For this catalog feature, the reserved `existing` selector replaces generation with a local JSON input. The resolved plan removes the scanner step. The launcher passes `catalogPath` only to installation review and installation. The file must be a regular local JSON file up to 32 MiB with a nonempty schema 1 catalog for the supported game build. The launcher checks SDK types, finite coordinates and unique placement IDs. The exact file digest binds review to installation. The generator's private review report is discarded.

Each argument is one object. `{"literal":"--offline"}` supplies a long option using the ID syntax after `--`. `{"input":"logos"}` refers to an input. Optional inputs require `"omitIfAbsent":true` and drop the entire argument when unselected. `{"path":"gameDir"}` refers to the configured game directory. Exactly one `{"path":"newOutputDir"}` refers to a new staging directory. These stay symbolic in the plan. There are no shell command strings.

Feature `install.to` names a data directory beneath `mods/`. List the individual `files` and complete `directories` to place there. Use at least one output. `required` and input `requiredOutputs` list files to check inside those directories. `cache` lists disposable subdirectories. None of these checks may overlap.

Use relative paths with forward slashes, a trailing slash for directories and a maximum length of 240 bytes. Use ASCII letters, digits, dots, spaces, underscores, plus signs and hyphens. Avoid leading or trailing dots or spaces and reserved Windows device names. Destination ownership includes whole generated directories. Paths must be disjoint even after case folding, including across different optional features.

## Dependency downloads

The launcher checks the manifest and package when both files are selected and repeats the check on transfer. It resolves the plan from the original text. Changing a selection stops the previous cache scan. Reviewing a package does not start any download.

- Automatic transfers support HTTPS GitHub release assets at `github.com/OWNER/REPO/releases/download/TAG/FILE` and files at `raw.githubusercontent.com/OWNER/REPO/REF/PATH`. Use simple ASCII path segments with letters, digits, dots, underscores, hyphens or plus signs. Omit queries and fragments. Release downloads may follow one HTTPS redirect to `release-assets.githubusercontent.com` or `objects.githubusercontent.com`. Raw files must be served directly.
- Other accepted HTTPS sources require a file chosen by the user. Local files must be regular files on a local path. A bad local choice fails without a network fallback. Each new download requires approval for that specific digest.
- Select at most 64 distinct inputs, 2 GiB per input and 4 GiB combined. The launcher verifies exact length and SHA-256 while streaming to a temporary file. Only a complete verified input replaces its cache entry. A failed or canceled batch can leave earlier verified inputs available for reuse.
- The launcher stores opaque files named by lowercase SHA-256 under `vickimod-mod-inputs-v1/` in its per-user application cache. This cache is separate from the game and shader caches. Contents are rechecked on reuse. To clear downloaded inputs, close the launcher and remove only that subfolder. Keep a separate backup of files you need offline.

## Launcher API and trust

The Tauri commands receive the original manifest as a string to preserve duplicate field detection. `inspect_mod_manifest({manifest})` returns the validated catalog. `plan_mod_install({manifest, selections})` accepts 1–512 unique selectors. Specify `component`, `component/feature` or `component/feature/input`. Selecting a child includes its parents. Unknown selectors fail.

The plan contains a filtered `manifest`, the host `platform`, unique `downloads` in first-use order, `downloadBytes`, `estimatedOutputBytes` and `requiresToolApproval`. Requests with the same checksum count once. The total assumes an empty download cache. For a dual-platform `package-tool`, the plan exposes only the host's `platform`, `path` and `sha256`. The plan omits unselected arguments and merges selected input checks into `install.required`. Planning grants no permission to run code.

`review_mod_package` reads the selected JSON and ZIP. The launcher and optional command-line ZIP check verify the archive digest, presence of declared regular files and contents of all declared tools, including the executable for the other platform. They limit the ZIP and aggregate decompressed tools to 256 MiB each.

`mod_dependency_status` returns cached and manual-only digests for a selection. `cancel_mod_review` stops an obsolete cache check. `prepare_mod_dependencies` takes the two package paths, reviewed manifest, selectors, local files keyed by digest, approved download digests, batch ID and progress channel. `cancel_mod_dependencies` targets only the matching batch. A successful batch reports verified, imported, downloaded and reused counts.

## Approved VIckiMOD installations

The launcher supports the [combined recipe](examples/vickimod/vicki-mod.json) and the [earlier Vehicles recipe](examples/vickimod-vehicles/vicki-mod.json). For a single ZIP, `review_mod_package` reports the trust decision for the complete package, including unselected components.

| Result | Requirement |
| --- | --- |
| `pinned` | No signature file. The complete parsed manifest, including the ZIP and tool hashes, matches one of the built-in recipes. |
| `signed` | The adjacent `vicki-mod.json.sig` authenticates the exact JSON bytes with the built-in lugS0 SSH signing key in the `vicki-mod-v1` namespace. Only the release version, ZIP hash and hashes of the packaged tools may differ. Changes to the paths, commands or download inputs require an updated launcher recipe. |
| `unverified` | All other cases, including invalid signatures. Review and cache only. |

The [Real Car Logos 1.9 recipe](../launcher/src-tauri/src/mod_install/trust.rs) requires a signed combined manifest. It uses the same destinations and tool arguments as the dual-platform example, with data version `1.9.0`, format 1, updated download pins and a new credits path. The launcher checks the generated inventory for the selected ZIP and names option. Upgrading from 1.7 regenerates the data and removes only obsolete, unchanged model files owned by the previous installation.

For individual packages, pass `vickimod-index.json` as `packagePath` and the current `vicki-mod.json` as `manifestPath`. Both require separate signatures. The launcher verifies the manifest size and digest against the index, matches the release metadata and combined ZIP pin, and checks the recipe against the current built-in version. The returned `manifest` is a planning copy extended with seven fixed ASI mappings. Pass it back unchanged. The launcher rebuilds it from the signed originals each time. The review's `indexSha256` must match the installation preview's `packageSha256`.

Opening the index verifies metadata only. Before preparing dependencies or installing, the launcher checks Core and every selected sibling ZIP against its signed size, digest, exact inventory and internal checksums. Both platform tools must match the corresponding recipe pins. The selected archives share limits of 256 MiB compressed and 256 MiB expanded. Only approved payload files and pinned tools enter the in-memory staging archive. The combined ZIP is unnecessary.

The [VIckiMOD build instructions](https://github.com/lugS0/VIckiMOD/blob/main/docs/releasing.md) cover generating and signing both documents. Changing the recipe or key requires launcher review. An author-supplied checksum alone never grants execution permission.

`preview_mod_install` reopens the selected files, resolves the plan and checks the configured destination. `install_mod_package` checks that same preview against the newly verified package, selected input digests, saved folders, destinations and tools. It requires native-code approval and separate matching digests for each selected tool (`approvedGenerator` and `approvedTool`). These calls never download dependencies.

The installer stages only selected files in a temporary directory on the runtime volume. For an import it rechecks local input bytes while copying, runs the approved native importer directly with `--offline`, the local ZIP, game folder, new output folder and optional names list, and copies the original credits. The helper runs under the current user account without a sandbox. The launcher verifies all generated files against the expected SHA-256 inventory, including the optional names file when selected.

### Managed installations

The launcher writes `vickimod-install.json` to the runtime root. This local record contains the package version and digest, resolved selectors, per-feature compatibility information and relative file paths with SHA-256 and ownership. A matching file already on disk remains unowned. The record cannot introduce arbitrary destinations. The launcher checks package paths against its compiled recipe, restricts the catalog to one path and checks the complete vehicle inventory against a reviewed hash.

`managed_mod_status` checks file contents and recognizes parked plugins. `plan_managed_mod_install` verifies the package and omits preparation for compatible, complete assets. Compatibility includes `gameBuild`, `dataVersion`, `dataFormat` and the hashes of selected inputs. Bump `dataVersion` when output semantics change, including catalog classification changes. Bump `dataFormat` when readers need a new representation. A package rebuild or new tool digest alone preserves compatibility. New recipes still require launcher review. Explicit local catalog selection always goes through validation.

For individual packages the receipt stores the signed index digest. Only the same index and version can carry forward intact omitted plugins and their generated files. A different release requires all installed selections.

### Managed removal

These are internal launcher commands. Each requires a fresh managed status and a batch ID. None needs an archive or network connection.

| Command | Scope |
| --- | --- |
| `remove_mod_plugins` | A nonempty list of distinct installed plugin IDs. Reject Core, feature IDs and paths. Remove the corresponding selections, options and ZIP hashes. Preserve Core, other plugins and their ownership records. |
| `remove_retained_mod_data` | Only named generated inventories for removed plugins. Refuse active, unknown or shared targets. |
| `uninstall_mod_package` | The entire managed set. Keep Core when other VIckiMOD plugins still need it. |

Plugin and full removal retain generated files unless explicitly selected for deletion. The launcher compares managed file hashes and checks both mod directories for unmanaged copies, including disabled ones. Shared inventories stay protected. Only unchanged files owned by the installer can be removed. The launcher stops if the runtime or reviewed status changes.

After approval the launcher holds the runtime lock, verifies reviewed bytes, moves replaced files into private recovery storage and publishes the new record last. It rolls back handled failures and reports incomplete recovery. A forced exit, power loss or side effects of native code can still require manual recovery. Verified inputs remain cached.

## Test an unsigned VIckiMOD preview

Run these checks from the VIcki checkout after building a local
[VIckiMOD preview](https://github.com/lugS0/VIckiMOD/blob/main/docs/releasing.md#rehearse-locally).
Adjust the sibling checkout path if needed.

```powershell
$env:VICKIMOD_PREVIEW = (Resolve-Path ../vickimod/dist/preview).Path
cargo test --locked --offline --manifest-path launcher/src-tauri/Cargo.toml vickimod_preview -- --ignored
```

The tests verify that the launcher rejects the unsigned package and the
preview source identifier. A test publisher signs an in-memory copy of the
index with the preview suffix removed. All ten individual packages must
assemble to the same installable bytes as the combined ZIP. A separate
test checks the Core and Vehicles file transaction in a temporary runtime,
including reinstall and removal. It runs no package tools and changes no
trusted keys. Use the signed release test below to check publisher trust.

## Test a local split release

Set `VICKI_TEST_SPLIT_RELEASE` to the absolute path of a folder containing both signed JSON files, their signatures and all ten individual ZIPs. This optional test uses a temporary runtime, simulates a failed publication, adds plugins without their predecessors' archives and checks disabled state, settings and catalog reuse. It requires no game or network access.

```sh
cargo test --locked --manifest-path launcher/src-tauri/Cargo.toml local_split_release -- --ignored --nocapture
```

## Test the vehicle downloads and cache

On Windows or Linux x64, set `VICKI_TEST_MOD_ZIP` to the absolute path of the ZIP matching the [combined recipe](examples/vickimod/vicki-mod.json). Run this opt-in check with network access. It downloads the original Real Car Logos v1.7 ZIP and `VEHICLES.md` (about 319 MB total) to a temporary cache. It verifies both files, then repeats the combined Vehicles and Interiors request without download approval. The second pass must reuse both files. This check needs no game files and runs neither preparation tool.

~~~sh
cargo test --locked --manifest-path launcher/src-tauri/Cargo.toml vickimod_vehicles_download_and_offline_reuse -- --ignored --nocapture
~~~

## Test catalog installation

The standard tests use fixtures. On Windows or Linux x64, set `VICKI_TEST_MOD_ZIP` to the absolute path of the ZIP matching the [combined recipe](examples/vickimod/vicki-mod.json) and `VICKI_TEST_GAME_FOLDER` to the supported game folder. This optional offline test runs the bundled native generator in a temporary runtime, checks for 2,590 placements and reinstalls from the resulting catalog without running the generator again. Set `VICKI_TEST_CATALOG_REFERENCE` to an absolute JSON path to compare the whole installed catalog with a known reference.

~~~sh
cargo test --locked --manifest-path launcher/src-tauri/Cargo.toml live_vickimod_interiors_install -- --ignored --nocapture
~~~

## Test vehicle repair and removal

On Windows or Linux x64, keep the ZIP and game folder variables above. Set `VICKI_TEST_MOD_MANIFEST` to the matching JSON file and `VICKI_TEST_LOGOS` to the original ZIP specified by that manifest (1.7 or 1.9). Optionally set `VICKI_TEST_VEHICLE_NAMES` to the matching names list. Allow space for two copies of the generated data during repair. The command enables optimized SHA-256 in this test build because each verification reads the entire import.

~~~sh
cargo test --config profile.test.package.sha2.opt-level=3 --locked --manifest-path launcher/src-tauri/Cargo.toml offline_vickimod_vehicles_install -- --ignored --nocapture
~~~

The test takes the cached ZIP offline for a reinstall, restores it, deletes a generated file and checks the repaired bytes. Both installation tests also reject a stale uninstall confirmation, retain generated data by default and test explicit removal. All changes stay inside temporary runtimes.

[Planner and tests](../launcher/src-tauri/src/mod_plan/) · [Transfers and cache](../launcher/src-tauri/src/mod_dependencies.rs) · [Installer](../launcher/src-tauri/src/mod_install.rs) · [Mod setup](modding.md)
