# Mod installation plans

**Developer preview · schema 1.** A `vodka-mod.json` file describes one ZIP, its components and optional data preparation. The launcher can inspect that description and calculate a plan without a game installation. The current Mods page still uses [manual installation](modding.md). No launcher command downloads dependencies, executes mod tools or applies a plan in this preview.

## Try Six Vehicles

Run from the repository root with the [launcher build prerequisites](../README.md#build-from-source). The [Six Vehicles example](examples/six-vehicles/vodka-mod.json) describes the shared core and one plugin from a Six Mods Windows x64 package. The other plugins in the archive remain unselected. The example pins one specific build. A freshly rebuilt ZIP or tool can have a different checksum.

```powershell
$manifest = 'docs/examples/six-vehicles/vodka-mod.json'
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

The two imports require a Windows x64 preparation tool. On Linux you can inspect the full catalog and plan the plugin without that feature. A selection requiring a Windows helper fails on a Linux host. The `platform` field describes where a preparation tool runs. A valid plan cannot establish in-game compatibility.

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

`prepare` is an ordered list of typed requests. The planner accepts two forms.

| Step | Fields and behavior |
| --- | --- |
| `package-tool` | Optional first step. `path` identifies a tool inside `tools/` in the package. Pin its `sha256`. Use `platform` of `windows-x86_64` with an `.exe` or `linux-x86_64` with an extensionless binary. Supply up to 64 typed `args`. |
| `copy-zip-member` | Name a required `input`, a single relative ZIP `member` and a unique `to` file listed in the feature's outputs. Without a tool, copies must account for all outputs and cannot generate directories. |

Each argument is one object. `{"literal":"--offline"}` supplies a long option using the ID syntax after `--`. `{"input":"logos"}` refers to an input. Optional inputs require `"omitIfAbsent":true` and drop the entire argument when unselected. `{"path":"gameDir"}` refers to the configured game directory. Exactly one `{"path":"newOutputDir"}` refers to a new staging directory. These stay symbolic in the plan. There are no shell command strings.

Feature `install.to` names a data directory beneath `mods/`. List the individual `files` and complete `directories` to place there. Use at least one output. `required` and input `requiredOutputs` list files to check inside those directories. `cache` lists disposable subdirectories. None of these checks may overlap.

Use relative paths with forward slashes, a trailing slash for directories and a maximum length of 240 bytes. Use ASCII letters, digits, dots, spaces, underscores, plus signs and hyphens. Avoid leading or trailing dots or spaces and reserved Windows device names. Destination ownership includes whole generated directories. Paths must be disjoint even after case folding, including across different optional features.

## Preview API and trust

The Tauri commands receive the original manifest as a string to preserve duplicate field detection. `inspect_mod_manifest({manifest})` returns the validated catalog. `plan_mod_install({manifest, selections})` accepts 1–512 unique selectors. Specify `component`, `component/feature` or `component/feature/input`. Selecting a child includes its parents. Unknown selectors fail.

The plan contains a filtered `manifest`, the host `platform`, unique `downloads` in first-use order, `downloadBytes`, `estimatedOutputBytes` and `requiresToolApproval`. Requests with the same checksum count once. The total assumes an empty download cache. The plan omits unselected arguments and merges selected input checks into `install.required`. Planning grants no permission to run code.

The optional command-line ZIP check verifies the whole archive digest, presence of declared regular files and the contents of declared tools. It limits the ZIP and aggregate decompressed tools to 256 MiB each. Neither a matching digest nor a tool approval flag authenticates a publisher. Treat every manifest, string and tool as untrusted. A future installer must check publisher trust, download destinations and redirects, actual file contents, output containment, conflicts with existing installations and user approval at the point of use. A preview is never an executable instruction.

[Planner and tests](../launcher/src-tauri/src/mod_plan/) · [Six Vehicles example](examples/six-vehicles/vodka-mod.json) · [Manual mod setup](modding.md)
