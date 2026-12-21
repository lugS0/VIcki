# Package the local Six share ZIP

The [public Windows ZIP](building.md#build-the-public-windows-zip) downloads runtime components through the launcher on first use. For local distribution, use the [Six packer](../scripts/pack-vodka-share.ps1) to combine already built executables with a matching shader set, runtime components, the PC preset and portable helpers. **All share profiles exclude mods.**

## Prepare the inputs

The default layout uses three sibling directories. Only the relative positions matter. The checkout may have any name.

```text
workspace/
├── six-vodka/        Source checkout with scripts/ and build outputs
├── vodka-runtime/    Runtime components and bindings.ini
└── dist/             Share ZIP output
```

1. Build the runtime and launcher together from the intended revision. The base package under `dist/vodka-win64/` inside the checkout is also a source of executable and shader candidates.
2. Prepare a clean runtime folder. All profiles require `SDL3.dll`, `bindings.ini` and `D3D12/`. Lean and Full also require `dlss/nvngx_dlss.dll` and `fsr/`. Review `bindings.ini` before sharing because the packer copies it from that folder.
3. Install any required runtime components through **System → Runtimes** or the [PowerShell downloader](configuration.md#direct-powershell-launch). Review the included third-party notices before distribution.

## Create the ZIP

From the checkout root in PowerShell, run the versioned entry point.

```powershell
.\scripts\pack-vodka-share.cmd
```

The default output is `..\dist\vodka-share-amd-nvidia.zip` relative to the checkout. The packer replaces an existing output with the same name. Use distinct output paths to keep multiple profiles.

```powershell
.\scripts\pack-vodka-share.cmd -Profile Full -RuntimeDir ..\vodka-runtime -OutputPath ..\dist\vodka-full.zip
```

| Profile | Runtime directories considered |
| --- | --- |
| `CoreOnly` | `D3D12/` and `ultrawide/` |
| `Lean` (default) | CoreOnly plus `dlss/`, `fsr/`, `streamline/` and `mfg/`. Omits `nvngx_dlssnr.dll`. |
| `Full` | All Lean directories including the neural rendering DLL when present, plus `dlss-int8/` and `xess/`. |

The packer includes optional directories only when present. Every profile includes the selected core, launcher, shaders, standard PC keymap, clean input settings and helper scripts. Keep the default exclusions for user keymaps, saves and caches when sharing. Check any optional `README-SETUP.md` in the workspace output directory because the packer includes it when present.

## How matching works

[Input selection](../scripts/vodka-share-inputs.ps1) reads embedded `VODKA-BUILD-ID` values without starting the executables. It searches build outputs, the runtime folder and the base package. The newest complete eligible pair wins by the timestamp in its ID.

- A build can remain eligible across changes limited to the root `.gitignore`, the share packer, its input selector and its regression test. Other committed changes, including documentation, require a fresh pair.
- If two pairs are ambiguous, specify `-VodkaExePath` and `-LauncherExePath`. Explicit paths still have to pass the identity checks.
- Shader selection uses the release file list from source and the launcher's `SHADER_PACK_SHA256`. If verification fails, rebuild or restore the matching `shader-replace/` directory. Keep generated caches separate.

## Checks

The packer prints the archive SHA-256. Open `vodka-runtime/BUILD.txt` in the ZIP and compare the profile, source commit, build ID, shader fingerprint and executable hashes with the intended build. Check that no mods or personal data are present.

Run the synthetic packaging tests from the checkout root on Windows with Python installed.

```powershell
python -B scripts/tests/test_pack_vodka_share.py
```

See [license and credits](../README.md#license-and-credits) for source distribution and attribution.

[Back to Six VODKA](../README.md)
